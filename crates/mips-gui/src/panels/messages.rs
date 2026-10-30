//! Assembler diagnostics and runtime messages. Each entry shows a coloured
//! kind icon, its source line (when it has one) and the text; clicking an
//! entry with a location jumps to that line in the editor. A toolbar filters
//! by kind or text and copies or clears the log.

use super::{Action, LogEntry, LogKind, MessageLog, PanelCtx};
use crate::panels::TabBadge;
use crate::run_loop::group_thousands;
use crate::theme::{self, Palette};
use eframe::egui::{self, Align2, Color32, CursorIcon, RichText, Sense, pos2, vec2};
use std::ops::Range;

/// Kinds in toolbar order (most important first).
const KINDS: [LogKind; 5] = [LogKind::Error, LogKind::Warning, LogKind::Runtime, LogKind::Success, LogKind::Info];

/// Seconds the "Copied" confirmation stays visible.
const COPIED_SECONDS: f64 = 2.0;

/// Position of a kind in [`KINDS`].
fn kind_index(kind: LogKind) -> usize {
    match kind {
        LogKind::Error => 0,
        LogKind::Warning => 1,
        LogKind::Runtime => 2,
        LogKind::Success => 3,
        LogKind::Info => 4,
    }
}

/// Icon shown before an entry.
pub fn kind_icon(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Error => "✖",
        LogKind::Warning => "⚠",
        LogKind::Runtime => "⏵",
        LogKind::Success => "✔",
        LogKind::Info => "ℹ",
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

/// What the kind's filter toggle shows / hides.
fn kind_description(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Error => "errors (assembly errors and runtime errors)",
        LogKind::Warning => "warnings",
        LogKind::Runtime => "runtime messages (exceptions, program exit)",
        LogKind::Success => "success messages",
        LogKind::Info => "informational messages",
    }
}

/// Accent colour of a kind.
pub fn kind_color(kind: LogKind, pal: &Palette) -> Color32 {
    match kind {
        LogKind::Error => pal.error,
        LogKind::Warning => pal.warning,
        LogKind::Runtime => pal.pc_marker,
        LogKind::Success => pal.success,
        LogKind::Info => pal.info,
    }
}

/// Which entries are listed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Filter {
    /// Per kind, indexed by [`kind_index`].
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
        self.show.iter().any(|s| !s) || !self.text.is_empty()
    }
}

/// One displayed row: one line of an entry's text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    /// Index into `MessageLog::entries`.
    entry: usize,
    /// First line of its entry (shows the icon and location).
    first: bool,
    /// Byte range of this line within the entry's text (without `\r\n`).
    text: Range<usize>,
}

/// Append the display rows of entry `idx` (one per line of its text).
fn push_rows(rows: &mut Vec<Row>, idx: usize, entry: &LogEntry) {
    let mut start = 0;
    let mut first = true;
    for line in entry.text.split('\n') {
        let end = start + line.trim_end_matches('\r').len();
        rows.push(Row { entry: idx, first, text: start..end });
        first = false;
        start += line.len() + 1;
    }
}

/// Split the entries that pass `filter` into display rows.
#[cfg(test)]
fn build_rows(entries: &[LogEntry], filter: &Filter) -> Vec<Row> {
    let mut rows = Vec::new();
    for (idx, entry) in entries.iter().enumerate().filter(|(_, e)| filter.accepts(e)) {
        push_rows(&mut rows, idx, entry);
    }
    rows
}

/// The repeat badge of an entry, e.g. `x 1,234` (empty when it occurred once).
pub fn repeat_label(entry: &LogEntry) -> String {
    if entry.repeat > 1 { format!("x {}", group_thousands(entry.repeat)) } else { String::new() }
}

/// Number of entries of each kind, indexed by [`kind_index`].
#[cfg(test)]
fn count_kinds(entries: &[LogEntry]) -> [usize; 5] {
    let mut counts = [0; 5];
    for e in entries {
        counts[kind_index(e.kind)] += 1;
    }
    counts
}

/// The "L12" location column of an entry.
fn location_label(entry: &LogEntry) -> String {
    match entry.loc {
        Some(loc) if loc.file == 0 => format!("L{}", loc.line),
        Some(loc) => format!("#{}:L{}", loc.file, loc.line),
        None => String::new(),
    }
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

/// All entries passing `filter`, one per line.
fn copy_text(entries: &[LogEntry], filter: &Filter) -> String {
    entries.iter().filter(|e| filter.accepts(e)).map(entry_text).collect::<Vec<_>>().join("\n")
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

/// The Messages panel.
pub struct MessagesPanel {
    filter: Filter,
    rows: Vec<Row>,
    rows_key: Option<RowsKey>,
    /// `log.entries[..rows_entries]` have been split into `rows` and counted.
    rows_entries: usize,
    counts: [usize; 5],
    /// Longest row, in characters (for the horizontal scroll width).
    max_chars: usize,
    /// Widest location label, in characters.
    loc_chars: usize,
    /// Log generation seen last frame (to scroll to new messages).
    last_generation: Option<u64>,
    /// `MessageLog::clears` and `dropped` seen last frame (to keep the selection
    /// on the same entry when old entries are dropped).
    last_clears: u64,
    last_dropped: u64,
    scroll_to_end: bool,
    /// Entry the user last clicked.
    selected: Option<usize>,
    /// When "Copy all" was last pressed (for the confirmation).
    copied_at: Option<f64>,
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
            max_chars: 0,
            loc_chars: 0,
            last_generation: None,
            last_clears: 0,
            last_dropped: 0,
            scroll_to_end: false,
            selected: None,
            copied_at: None,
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
            self.loc_chars = 0;
            self.max_chars = 0;
            self.rows_key = Some(RowsKey { clears: log.clears, dropped: log.dropped, filter: self.filter.clone() });
        }
        for (idx, entry) in log.entries.iter().enumerate().skip(self.rows_entries) {
            self.counts[kind_index(entry.kind)] += 1;
            self.loc_chars = self.loc_chars.max(location_label(entry).chars().count());
            if !self.filter.accepts(entry) {
                continue;
            }
            let first_new = self.rows.len();
            push_rows(&mut self.rows, idx, entry);
            for r in &self.rows[first_new..] {
                self.max_chars = self.max_chars.max(entry.text[r.text.clone()].chars().count());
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

    /// Draw the Messages tab: filter toolbar and the (virtualised) message list.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        let now = ui.input(|i| i.time);
        if self.last_generation != Some(cx.log.generation) {
            self.scroll_to_end = !cx.log.entries.is_empty();
            self.follow_selection(cx.log);
            self.last_generation = Some(cx.log.generation);
        }
        self.refresh_rows(cx.log);
        self.toolbar(ui, cx, &pal, now);

        if cx.log.entries.is_empty() {
            empty_state(ui, "No messages yet. Assemble the program (F3) to see errors and warnings here.");
            return;
        }
        if self.rows.is_empty() {
            empty_state(ui, "No messages match the current filters.");
            return;
        }
        self.list(ui, cx, &pal);
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, pal: &Palette, now: f64) {
        ui.horizontal(|ui| {
            for kind in KINDS {
                let i = kind_index(kind);
                let n = self.counts[i];
                let text = RichText::new(format!("{} {n}", kind_icon(kind))).color(kind_color(kind, pal));
                let verb = if self.filter.show[i] { "Hide" } else { "Show" };
                ui.toggle_value(&mut self.filter.show[i], text)
                    .on_hover_text(format!("{verb} {} ({n} in the log)", kind_description(kind)));
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.filter.text).desired_width(130.0).hint_text("Filter text…"))
                .on_hover_text("Only list messages containing this text (upper/lower case is ignored)");
            if !self.filter.text.is_empty() && ui.small_button("✖").on_hover_text("Clear the text filter").clicked() {
                self.filter.text.clear();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let has_entries = !cx.log.entries.is_empty();
                if ui
                    .add_enabled(has_entries, egui::Button::new("🗑 Clear").small())
                    .on_hover_text("Remove every message from the log")
                    .clicked()
                {
                    cx.log.clear();
                    self.selected = None;
                }
                let what =
                    if self.filter.is_filtering() { "the messages listed (filters apply)" } else { "every message" };
                if ui
                    .add_enabled(has_entries, egui::Button::new("📋 Copy all").small())
                    .on_hover_text(format!("Copy {what} to the clipboard as text"))
                    .clicked()
                {
                    ui.ctx().copy_text(copy_text(&cx.log.entries, &self.filter));
                    self.copied_at = Some(now);
                }
                if let Some(t) = self.copied_at {
                    if now - t < COPIED_SECONDS {
                        ui.label(RichText::new("Copied").color(pal.success));
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(COPIED_SECONDS));
                    } else {
                        self.copied_at = None;
                    }
                }
            });
        });
    }

    fn list(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, pal: &Palette) {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let (row_height, char_width) = ui.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
        let row_height = row_height + 3.0;
        let icon_w = row_height;
        let loc_w = if self.loc_chars > 0 { (self.loc_chars as f32 + 1.0) * char_width } else { 0.0 };
        let text_x = 4.0 + icon_w + 4.0 + loc_w;
        let content_w = text_x + self.max_chars as f32 * char_width + 8.0;
        let total = self.rows.len();
        let mut clicked: Option<usize> = None;
        let mut goto: Option<mips_core::SourceLoc> = None;

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut area =
                egui::ScrollArea::both().id_salt("messages_list").auto_shrink([false, false]).stick_to_bottom(true);
            if std::mem::take(&mut self.scroll_to_end) {
                // Exactly the bottom (scrolling past it would draw a frame of blank rows).
                area = area.vertical_scroll_offset((total as f32 * row_height - ui.available_height()).max(0.0));
            }
            area.show_rows(ui, row_height, total, |ui, range| {
                let width = ui.available_width().max(content_w);
                for row in &self.rows[range] {
                    let Some(entry) = cx.log.entries.get(row.entry) else { continue };
                    let (_, rect) = ui.allocate_space(vec2(width, row_height));
                    let resp = ui.interact(rect, row_id(row), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let painter = ui.painter();
                    let accent = kind_color(entry.kind, pal);
                    if self.selected == Some(row.entry) {
                        painter.rect_filled(rect, 0, pal.info.gamma_multiply(0.18));
                    } else if resp.hovered() {
                        painter.rect_filled(rect, 0, pal.muted.gamma_multiply(0.15));
                    }
                    let yc = rect.center().y;
                    if row.first {
                        painter.text(
                            pos2(rect.left() + 4.0 + icon_w / 2.0, yc),
                            Align2::CENTER_CENTER,
                            kind_icon(entry.kind),
                            font.clone(),
                            accent,
                        );
                        let loc = location_label(entry);
                        if !loc.is_empty() {
                            let x = rect.left() + 4.0 + icon_w + 4.0;
                            painter.text(pos2(x, yc), Align2::LEFT_CENTER, loc, font.clone(), pal.muted);
                        }
                    }
                    let text_color = match entry.kind {
                        LogKind::Error => pal.error,
                        LogKind::Warning => pal.warning,
                        _ => ui.visuals().text_color(),
                    };
                    let line = entry.text.get(row.text.clone()).unwrap_or_default();
                    painter.text(pos2(rect.left() + text_x, yc), Align2::LEFT_CENTER, line, font.clone(), text_color);
                    // How often a repeated event occurred, at the right edge so it
                    // stays visible (and live) however the list is scrolled.
                    let badge = if row.first { repeat_label(entry) } else { String::new() };
                    if !badge.is_empty() {
                        let right = ui.clip_rect().right().min(rect.right()) - 4.0;
                        let galley = painter.layout_no_wrap(badge, font.clone(), accent);
                        let size = galley.size() + vec2(8.0, 0.0);
                        let bg = egui::Rect::from_min_size(pos2(right - size.x, yc - size.y / 2.0), size);
                        painter.rect_filled(bg, 3, ui.visuals().extreme_bg_color);
                        painter.galley(bg.min + vec2(4.0, 0.0), galley, accent);
                    }

                    if resp.clicked() {
                        clicked = Some(row.entry);
                        goto = entry.loc;
                    }
                    // Repeat the full text in the tooltip only when it may not be
                    // fully visible (long or multi-line messages).
                    let line_w = text_x + line.chars().count() as f32 * char_width;
                    let hidden = entry.text.contains('\n') || line_w > ui.clip_rect().width();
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
                    resp.context_menu(|ui| {
                        if ui.button("Copy message").clicked() {
                            ui.ctx().copy_text(entry_text(entry));
                            ui.close();
                        }
                        if let Some(loc) = entry.loc
                            && ui.button(format!("Go to line {}", loc.line)).clicked()
                        {
                            goto = Some(loc);
                            ui.close();
                        }
                    });
                }
            });
        });
        if let Some(i) = clicked {
            self.selected = Some(i);
        }
        if let Some(loc) = goto {
            cx.act(Action::GotoSource(loc));
        }
    }
}

/// Stable widget id of a row (entry index + line offset).
fn row_id(row: &Row) -> egui::Id {
    egui::Id::new(("mips_messages_row", row.entry, row.text.start))
}

/// Centred, de-emphasised placeholder text.
fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.centered_and_justified(|ui| {
        ui.label(RichText::new(text).weak());
    });
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl MessagesPanel {
    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::editor::test_harness::{Harness, click};
    use mips_core::SourceLoc;

    fn entry(kind: LogKind, text: &str, line: Option<u32>) -> LogEntry {
        LogEntry::new(kind, text, line.map(|l| SourceLoc::new(0, l)))
    }

    fn sample() -> Vec<LogEntry> {
        vec![
            entry(LogKind::Info, "Assembling untitled.asm", None),
            entry(LogKind::Error, "unknown instruction `ad`", Some(3)),
            entry(LogKind::Warning, "label `x` never used\r\nsecond line", Some(7)),
            entry(LogKind::Success, "Assembled 4 instructions", None),
        ]
    }

    #[test]
    fn rows_split_lines_and_follow_filters() {
        let entries = sample();
        let rows = build_rows(&entries, &Filter::default());
        assert_eq!(rows.len(), 5, "the warning has two lines");
        assert_eq!(rows[2], Row { entry: 2, first: true, text: 0..20 });
        assert_eq!(&entries[2].text[rows[2].text.clone()], "label `x` never used");
        assert_eq!(rows[3].entry, 2);
        assert!(!rows[3].first);
        assert_eq!(&entries[2].text[rows[3].text.clone()], "second line");

        let only_errors = Filter { show: [true, false, false, false, false], ..Filter::default() };
        let rows = build_rows(&entries, &only_errors);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].entry, 1);

        let text = Filter { text: "ASSEMBLED".into(), ..Filter::default() };
        assert_eq!(build_rows(&entries, &text).iter().map(|r| r.entry).collect::<Vec<_>>(), vec![3]);
        assert!(text.is_filtering());
        assert!(!Filter::default().is_filtering());
    }

    #[test]
    fn counts_by_kind() {
        let counts = count_kinds(&sample());
        assert_eq!(counts[kind_index(LogKind::Error)], 1);
        assert_eq!(counts[kind_index(LogKind::Warning)], 1);
        assert_eq!(counts[kind_index(LogKind::Runtime)], 0);
        assert_eq!(counts[kind_index(LogKind::Info)], 1);
        for (i, k) in KINDS.iter().enumerate() {
            assert_eq!(kind_index(*k), i);
        }
    }

    #[test]
    fn copied_text() {
        let entries = sample();
        assert_eq!(entry_text(&entries[1]), "[error] line 3: unknown instruction `ad`");
        assert_eq!(entry_text(&entries[0]), "[info] Assembling untitled.asm");
        let included = LogEntry::new(LogKind::Error, "bad", Some(SourceLoc::new(2, 9)));
        assert_eq!(entry_text(&included), "[error] file #2 line 9: bad");
        let repeated = LogEntry { repeat: 1234, ..entry(LogKind::Runtime, "Exception", Some(4)) };
        assert_eq!(entry_text(&repeated), "[runtime] line 4: Exception (x 1,234)");
        assert_eq!(repeat_label(&repeated), "x 1,234");
        assert_eq!(repeat_label(&included), "");
        let mut f = Filter::default();
        f.show[kind_index(LogKind::Info)] = false;
        let all = copy_text(&entries, &f);
        assert_eq!(all.lines().next(), Some("[error] line 3: unknown instruction `ad`"));
        assert!(!all.contains("[info]"));
    }

    #[test]
    fn location_labels() {
        assert_eq!(location_label(&entry(LogKind::Error, "x", Some(12))), "L12");
        assert_eq!(location_label(&entry(LogKind::Info, "x", None)), "");
        let inc = LogEntry::new(LogKind::Error, "x", Some(SourceLoc::new(1, 4)));
        assert_eq!(location_label(&inc), "#1:L4");
    }

    fn draw(h: &mut Harness, panel: &mut MessagesPanel) {
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }

    #[test]
    fn clicking_an_entry_jumps_to_its_line() {
        let mut h = Harness::new("");
        let mut panel = MessagesPanel::new();
        draw(&mut h, &mut panel); // empty state
        h.log.entries = sample();
        h.log.generation += 1;
        draw(&mut h, &mut panel);
        draw(&mut h, &mut panel);
        let row = Row { entry: 1, first: true, text: 0..entries_len(&h.log, 1) };
        let rect = h.ctx.read_response(row_id(&row)).expect("row drawn").rect;
        assert!(rect.top() >= 0.0, "rows are not drawn scrolled out of view after new messages");
        click(&mut h, rect.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::GotoSource(SourceLoc::new(0, 3))]);
        assert_eq!(panel.selected, Some(1));
        // Entries without a location select but do not navigate.
        let row = Row { entry: 0, first: true, text: 0..entries_len(&h.log, 0) };
        let rect = h.ctx.read_response(row_id(&row)).expect("row drawn").rect;
        click(&mut h, rect.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions.len(), 1);
        assert_eq!(panel.selected, Some(0));
    }

    fn entries_len(log: &MessageLog, i: usize) -> usize {
        log.entries[i].text.split('\n').next().map_or(0, |l| l.trim_end_matches('\r').len())
    }

    #[test]
    fn filters_and_clearing() {
        let mut h = Harness::new("");
        let mut panel = MessagesPanel::new();
        h.log.entries = sample();
        h.log.generation = 1;
        draw(&mut h, &mut panel);
        assert_eq!(panel.rows.len(), 5);
        assert!(!panel.scroll_to_end, "consumed by the list");
        panel.filter.show = [false; 5];
        draw(&mut h, &mut panel);
        assert!(panel.rows.is_empty(), "everything filtered out shows the empty state");
        panel.filter = Filter::default();
        panel.selected = Some(3);
        h.log.clear();
        draw(&mut h, &mut panel);
        assert!(panel.rows.is_empty());
        assert_eq!(panel.selected, None, "selection of removed entries is dropped");
        assert_eq!(panel.counts, [0; 5]);
    }

    #[test]
    fn many_messages_render() {
        let mut h = Harness::new("");
        let mut panel = MessagesPanel::new();
        for i in 0..50_000 {
            h.log.push(LogKind::Runtime, format!("exception {i} at 0x{:08x}", 0x0040_0000 + 4 * i));
        }
        let start = std::time::Instant::now();
        for _ in 0..5 {
            draw(&mut h, &mut panel);
        }
        assert!(start.elapsed().as_secs_f64() < 10.0, "took {:?}", start.elapsed());
        // The log keeps the newest entries plus a note saying how many were dropped.
        assert_eq!(panel.rows.len(), h.log.entries.len());
        assert!(h.log.entries.len() <= crate::panels::MAX_LOG_ENTRIES);
        assert!(h.log.entries[0].text.contains("earlier messages were dropped"));
    }

    /// Rows of every entry, rebuilt from scratch (what the incremental refresh must match).
    fn fresh_rows(log: &MessageLog, filter: &Filter) -> Vec<Row> {
        build_rows(&log.entries, filter)
    }

    #[test]
    fn new_entries_are_appended_without_rebuilding() {
        let mut h = Harness::new("");
        let mut panel = MessagesPanel::new();
        h.log.push(LogKind::Info, "first");
        draw(&mut h, &mut panel);
        // Mark the existing rows: a rebuild would replace them.
        panel.rows[0].first = false;
        h.log.push(LogKind::Warning, "two\nlines");
        h.log.push_at(LogKind::Error, "third", SourceLoc::new(0, 120));
        draw(&mut h, &mut panel);
        assert!(!panel.rows[0].first, "existing rows were kept, not rebuilt");
        assert_eq!(panel.rows[1..], fresh_rows(&h.log, &panel.filter)[1..]);
        assert_eq!(panel.counts, count_kinds(&h.log.entries));
        assert_eq!(panel.loc_chars, 4, "L120");
        // A filter change rebuilds.
        panel.filter.show[kind_index(LogKind::Warning)] = false;
        draw(&mut h, &mut panel);
        assert_eq!(panel.rows, fresh_rows(&h.log, &panel.filter));
        assert_eq!(panel.rows.len(), 2);
    }

    #[test]
    fn repeats_and_dropped_entries_keep_rows_and_selection_right() {
        use crate::panels::RepeatKey;
        let mut h = Harness::new("");
        let mut panel = MessagesPanel::new();
        let exception = |pc: u32| {
            (RepeatKey::Exception(mips_core::ExceptionCause::Overflow, pc), move || {
                LogEntry::new(LogKind::Runtime, format!("overflow at {pc:#x}"), Some(SourceLoc::new(0, 3)))
            })
        };
        let (key, make) = exception(0x0040_0000);
        h.log.push_repeating(key, make);
        draw(&mut h, &mut panel);
        let generation = h.log.generation;
        for _ in 0..500 {
            let (key, make) = exception(0x0040_0000);
            h.log.push_repeating(key, make);
        }
        assert_eq!(h.log.generation, generation, "a repeat is not a new message");
        draw(&mut h, &mut panel);
        assert_eq!(panel.rows.len(), 1);
        assert_eq!(h.log.entries[0].repeat, 501);
        assert!(!panel.scroll_to_end);

        // Fill the log until old entries are dropped; the selection stays on its entry.
        for i in 0..5_000 {
            h.log.push(LogKind::Info, format!("note {i}"));
        }
        draw(&mut h, &mut panel);
        panel.selected = Some(4_000); // "note 3999"
        for i in 5_000..12_000 {
            h.log.push(LogKind::Info, format!("note {i}"));
        }
        draw(&mut h, &mut panel);
        assert!(h.log.dropped > 0);
        assert_eq!(panel.rows, fresh_rows(&h.log, &panel.filter));
        let selected = panel.selected.expect("still selected");
        assert_eq!(h.log.entries[selected].text, "note 3999");
        // Once its entry is dropped, nothing is selected.
        for i in 12_000..20_000 {
            h.log.push(LogKind::Info, format!("note {i}"));
        }
        draw(&mut h, &mut panel);
        assert_eq!(panel.selected, None);
        assert_eq!(panel.rows, fresh_rows(&h.log, &panel.filter));
    }

    #[test]
    fn empty_entry_text_still_has_a_row() {
        let rows = build_rows(&[entry(LogKind::Info, "", None)], &Filter::default());
        assert_eq!(rows, vec![Row { entry: 0, first: true, text: 0..0 }]);
    }
}
