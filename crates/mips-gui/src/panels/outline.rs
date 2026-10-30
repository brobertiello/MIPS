//! Write dock Outline tab: the program's sections and labels (WA §2.5, §4.2).
//!
//! The model ([`model::build`]) is rebuilt once per document revision from
//! the text and its `.include`d files. Rows jump to their definition
//! (`Action::GotoSource`); a double-click on a procedure also selects its
//! label. The procedure or data label holding the editor's caret is hot.
//! Up / Down move the keyboard focus between rows and Enter jumps.

pub mod model;

#[cfg(test)]
mod dock_tests;
#[cfg(test)]
mod shots;

use self::model::{Fold, IncludeText, Item, ItemKind, Outline, Section};
use super::{Action, EditorSelect, PanelCtx, Tab, TabBadge};
use crate::document::Document;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::text::{self, Weight};
use crate::wb::{self, Icon, TypeRole, icons, metrics};
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, Id, Margin, Rect, Response, ScrollArea, Sense, Stroke, TextWrapMode, Ui,
    UiBuilder, pos2, vec2,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Above this many lines the top note gives the size instead of the hint.
pub const NOTE_LINES_ABOVE: u32 = 200;
/// The filter shows above this many labels.
pub const FILTER_ABOVE: usize = 30;
/// Above this many rows the list is virtualised (`show_rows`).
pub const VIRTUAL_ROWS_ABOVE: usize = 200;

/// The footer (verbatim, WA §4.2).
pub const FOOTER: &str =
    ".include files appear as their own branch \u{b7} labels used but never defined are flagged in Problems";
/// The footer when rows were folded or names cut (verbatim).
pub const FOOTER_FOLDED: &str = "Long names are cut with \u{2026} \u{2014} hover for the full name. Local labels are folded once there are more than 20.";
/// The empty state (verbatim): plain runs and the Mono runs between them.
pub const EMPTY_TITLE: &str = "No sections or labels yet.";
const EMPTY_RUNS: [(&str, bool); 7] = [
    ("Write ", false),
    (".data", true),
    (", ", false),
    (".text", true),
    (" or ", false),
    ("name:", true),
    (" and they\u{2019}ll be listed here.", false),
];

/// The note above the sections: the hint, or the size of a long file.
pub fn note(file: &str, outline: &Outline) -> String {
    if outline.lines > NOTE_LINES_ABOVE {
        format!(
            "{file} \u{b7} {} lines \u{b7} {} labels",
            group_thousands(u64::from(outline.lines)),
            group_thousands(outline.labels as u64)
        )
    } else {
        format!("Sections, labels and procedures in {file} \u{2014} click to jump")
    }
}

/// The name the document is shown under: the checked or built file's name
/// (an example's file name before it is saved), else the document's own.
pub fn display_name(doc: &Document) -> String {
    doc.live
        .files
        .first()
        .map(|f| f.name.clone())
        .or_else(|| doc.last_build.as_ref().map(|b| b.file_name.clone()))
        .unwrap_or_else(|| doc.file_name())
}

/// A folded group, by section and kind.
type GroupKey = (u16, String, Fold);

/// One drawn row.
enum Row<'a> {
    Head(&'a Section),
    Item {
        item: &'a Item,
        /// For a folded group: its key and whether it is open.
        group: Option<(GroupKey, bool)>,
        /// A row of an open group (indented).
        child: bool,
    },
}

/// What the cached outline was built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OutlineKey {
    doc: u64,
    revision: u64,
    includes: usize,
    data_bytes: Option<usize>,
}

/// What the cached include texts were read for.
type IncludesKey = (Vec<(String, Option<PathBuf>)>, u64, usize);

/// The Outline tab of the Write dock.
#[derive(Debug, Default)]
pub struct OutlinePanel {
    cache: Option<(OutlineKey, Arc<Outline>)>,
    includes: Option<(IncludesKey, Arc<Vec<IncludeText>>)>,
    /// Open folded groups.
    expanded: HashSet<GroupKey>,
    filter: String,
    /// A name was cut with "…" last frame (footer text).
    truncated: bool,
    /// (document id, revision, caret char index) → caret line.
    caret: Option<(u64, u64, usize, u32)>,
}

impl OutlinePanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The outline of the document (cached per revision).
    pub fn outline(&mut self, doc: &Document) -> Arc<Outline> {
        let includes = self.include_texts(doc);
        let data_bytes = doc.last_build.as_ref().filter(|b| b.program.is_some()).map(|b| b.stats.data_bytes);
        let key =
            OutlineKey { doc: doc.id, revision: doc.revision, includes: Arc::as_ptr(&includes) as usize, data_bytes };
        if let Some((k, outline)) = &self.cache
            && *k == key
        {
            return Arc::clone(outline);
        }
        let names = crate::lints::doc_names(&doc.text);
        let outline = Arc::new(model::build(&doc.text, &names, &includes, data_bytes));
        self.cache = Some((key, Arc::clone(&outline)));
        outline
    }

    /// The texts of the included files of the last check or build, read again
    /// whenever a new check or build lands.
    fn include_texts(&mut self, doc: &Document) -> Arc<Vec<IncludeText>> {
        let files = if doc.live.files.is_empty() {
            doc.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice())
        } else {
            doc.live.files.as_slice()
        };
        let list: Vec<(String, Option<PathBuf>)> =
            files.iter().skip(1).map(|f| (f.name.clone(), f.path.clone())).collect();
        let build = doc.last_build.as_ref().map_or(0, |b| Arc::as_ptr(b) as usize);
        let key = (list, doc.live.revision, build);
        if let Some((k, texts)) = &self.includes
            && *k == key
        {
            return Arc::clone(texts);
        }
        let texts: Vec<IncludeText> = key
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, (name, path))| {
                let text = crate::files::read_source(path.as_deref()?).ok()?.text;
                Some(IncludeText { file: u16::try_from(i + 1).ok()?, name: name.clone(), text })
            })
            .collect();
        let texts = Arc::new(texts);
        self.includes = Some((key, Arc::clone(&texts)));
        texts
    }

    /// The editor caret's line (1-based), when the editor has a caret.
    fn caret_line(&mut self, ctx: &egui::Context, doc: &Document) -> Option<u32> {
        let state = egui::text_edit::TextEditState::load(ctx, crate::panels::editor::text_id())?;
        let index: usize = state.cursor.char_range()?.primary.index.0;
        if let Some((id, rev, i, line)) = self.caret
            && (id, rev, i) == (doc.id, doc.revision, index)
        {
            return Some(line);
        }
        let line = 1 + doc.text.chars().take(index).filter(|&c| c == '\n').count() as u32;
        self.caret = Some((doc.id, doc.revision, index, line));
        Some(line)
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let outline = self.outline(cx.doc);
        let caret = self.caret_line(ui.ctx(), cx.doc);
        let s = metrics(ui).s;
        let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0 * s);
            if outline.is_empty() {
                empty_state(ui);
                return;
            }
            let show_filter = outline.labels > FILTER_ABOVE;
            if !show_filter {
                self.filter.clear();
            }
            self.top_row(ui, &note(&display_name(cx.doc), &outline), show_filter);
            self.list(ui, cx, &outline, caret);
        });
    }

    /// The note and, for long outlines, the filter.
    fn top_row(&mut self, ui: &mut Ui, note: &str, show_filter: bool) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let width = ui.available_width();
        let laid = text::glyph_text(ui, TypeRole::Body, note, p.muted, TextWrapping::no_max_width());
        let h = (24.0 * s).max(laid.size().y);
        let (row, response) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let mut right = row.right();
        if show_filter {
            let w = wb::metrics::text_w(ui, 110.0, false);
            let field = Rect::from_min_size(pos2(row.right() - w, row.center().y - 12.0 * s), vec2(w, 24.0 * s));
            let mut child = ui.new_child(UiBuilder::new().max_rect(field).id_salt("outline-filter"));
            let field_state = Field {
                text: &mut self.filter,
                id_salt: Id::new("outline-filter-field"),
                width: Some(w),
                hint: "Filter\u{2026}",
                state: FieldState::Normal,
                role: TypeRole::Ui,
            };
            text_field_h(&mut child, field_state, 24.0);
            right = field.left() - 8.0 * s;
        }
        let laid = text::glyph_text(
            ui,
            TypeRole::Body,
            note,
            p.muted,
            TextWrapping::truncate_at_width((right - row.left()).max(10.0)),
        );
        laid.paint(ui.painter(), pos2(row.left(), row.center().y - laid.size().y / 2.0), p.muted);
        if laid.galley.elided {
            response.on_hover_text(note);
        }
    }

    /// The rows to draw: sections, their items and open groups, or the filter's matches.
    fn rows<'a>(&self, outline: &'a Outline) -> Vec<Row<'a>> {
        let filter = self.filter.trim().to_lowercase();
        let mut rows = Vec::new();
        for section in &outline.sections {
            let mut items = Vec::new();
            if filter.is_empty() {
                for item in &section.items {
                    if let ItemKind::Folded(fold) = item.kind {
                        let key = (section.file, section.head.clone(), fold);
                        let open = self.expanded.contains(&key);
                        items.push(Row::Item { item, group: Some((key, open)), child: false });
                        if open {
                            items.extend(item.children.iter().map(|c| Row::Item { item: c, group: None, child: true }));
                        }
                    } else {
                        items.push(Row::Item { item, group: None, child: false });
                    }
                }
            } else {
                let all = section.items.iter().flat_map(|i| std::iter::once(i).chain(i.children.iter()));
                for item in all {
                    let listed = !matches!(item.kind, ItemKind::Folded(_) | ItemKind::NoHandler);
                    if listed && item.name.to_lowercase().contains(&filter) {
                        items.push(Row::Item { item, group: None, child: false });
                    }
                }
                if items.is_empty() {
                    continue;
                }
            }
            rows.push(Row::Head(section));
            rows.extend(items);
        }
        rows
    }

    /// The sections, scrolled, then the footer.
    fn list(&mut self, ui: &mut Ui, cx: &mut PanelCtx, outline: &Outline, caret: Option<u32>) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let rows = self.rows(outline);
        let mut activate: Option<usize> = None;
        let footer_text = if outline.folded || self.truncated { FOOTER_FOLDED } else { FOOTER };
        let footer_w = ui.available_width();
        let pad = vec2(10.0 * s, 8.0 * s);
        let footer = text::glyph_text(
            ui,
            TypeRole::Ui,
            footer_text,
            p.body,
            TextWrapping::wrap_at_width((footer_w - 2.0 * pad.x).max(10.0)),
        );
        let footer_h = footer.size().y + 2.0 * pad.y;
        let max_h = (ui.available_height() - footer_h - 10.0 * s).max(40.0);
        let item_h = 10.0 * s + text::row_height(ui, TypeRole::Body);
        let mut truncated = false;
        let mut clicked: Option<(usize, bool)> = None;
        let mut paint_row = |ui: &mut Ui, i: usize, row: &Row, fixed: bool| {
            match row {
                Row::Head(section) => {
                    let h = if fixed { item_h } else { 12.0 * s + text::row_height(ui, TypeRole::Input) };
                    head_row(ui, section, h);
                }
                Row::Item { item, group, child } => {
                    let hot = caret.is_some_and(|line| item.contains(0, line));
                    let open = group.as_ref().is_some_and(|(_, open)| *open);
                    let out = item_row(ui, item, item_h, hot, *child, open);
                    truncated |= out.truncated;
                    // Up / Down move the keyboard focus between rows (egui's
                    // directional focus); Enter clicks the focused row.
                    if out.response.gained_focus() {
                        out.response.scroll_to_me(None);
                    }
                    if out.response.clicked() {
                        out.response.request_focus();
                    }
                    if out.response.double_clicked() {
                        clicked = Some((i, true));
                    } else if out.response.clicked() {
                        clicked = Some((i, false));
                    }
                }
            }
        };
        ScrollArea::vertical().id_salt("outline-rows").auto_shrink([false, true]).max_height(max_h).show_viewport(
            ui,
            |ui, viewport| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                if rows.len() > VIRTUAL_ROWS_ABOVE {
                    // Virtualised: every row item_h high (WA §4.2).
                    let total = item_h * rows.len() as f32;
                    let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
                    let first = ((viewport.min.y / item_h).floor().max(0.0) as usize).min(rows.len());
                    let last = ((viewport.max.y / item_h).ceil().max(0.0) as usize + 1).min(rows.len());
                    for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                        let rect = Rect::from_min_size(
                            pos2(all.left(), all.top() + item_h * i as f32),
                            vec2(all.width(), item_h),
                        );
                        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("outline-row", i)));
                        paint_row(&mut child, i, row, true);
                    }
                } else {
                    for (i, row) in rows.iter().enumerate() {
                        if i > 0 && matches!(row, Row::Head(_)) {
                            ui.add_space(10.0 * s);
                        }
                        paint_row(ui, i, row, false);
                    }
                }
            },
        );
        self.truncated = truncated;
        // The footer: 1 px dashed border, padding 8 × 10.
        let (rect, _) = ui.allocate_exact_size(vec2(footer_w, footer_h), Sense::hover());
        wb::table::dashed_rect(ui.painter(), rect.shrink(0.5), Stroke::new(1.0, p.border));
        footer.paint(ui.painter(), rect.min + pad, p.body);

        if let Some((i, double)) = clicked {
            if double {
                if let Some(Row::Item { item, .. }) = rows.get(i)
                    && let Some(loc) = item.loc
                    && loc.file == 0
                    && matches!(item.kind, ItemKind::Entry | ItemKind::Procedure)
                {
                    cx.nav.editor_select =
                        Some(EditorSelect { loc, column: item.column + 1, len: item.name.chars().count() as u32 });
                    cx.act(Action::Focus(Tab::Editor));
                }
            } else {
                activate = Some(i);
            }
        }
        if let Some(Row::Item { item, group, .. }) = activate.and_then(|i| rows.get(i)) {
            if let Some((key, open)) = group {
                if *open {
                    self.expanded.remove(key);
                } else {
                    self.expanded.insert(key.clone());
                }
            } else if let Some(loc) = item.loc {
                cx.act(Action::GotoSource(loc));
            }
        }
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

/// A section header: Mono 13 bold name and an 11.5 `muted` note over a
/// `frame` rule (2 px ink in Light).
fn head_row(ui: &mut Ui, section: &Section, h: f32) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let name_font = text::font_weighted(ui, TypeRole::Input, Weight::Bold);
    let name_fmt = text::format_with(name_font, TypeRole::Input, p.ink);
    let gap = text::format_with(text::font(ui, TypeRole::Caption), TypeRole::Input, p.muted);
    let note = if section.note.is_empty() { String::new() } else { format!("  {}", section.note) };
    let runs = [(section.head.as_str(), name_fmt), (note.as_str(), gap)];
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::truncate_at_width(width));
    let rule = p.frame;
    let bottom = rect.bottom() - rule.width;
    laid.paint(ui.painter(), pos2(rect.left(), bottom - 6.0 * s - laid.size().y), p.ink);
    let y = rect.bottom() - rule.width / 2.0;
    ui.painter().hline(rect.x_range(), y, rule);
}

/// What drawing an item row gave.
struct ItemOut {
    response: Response,
    truncated: bool,
}

/// The icon and its colour for an item.
fn item_icon(kind: ItemKind, open: bool, p: &Palette) -> (Icon, Color32, f32) {
    match kind {
        // ▪ is a small square (about 3 px on the boards).
        ItemKind::Data => (Icon::Square, p.label, 0.5),
        ItemKind::Entry => (Icon::Play, p.label, 1.1),
        ItemKind::Procedure => (Icon::Function, p.label, 1.0),
        ItemKind::Local => (Icon::Dot, p.faint, 0.3),
        ItemKind::Duplicate => (Icon::Cross, p.error, 0.8),
        ItemKind::Macro => (Icon::DiamondOutline, p.label, 0.85),
        ItemKind::Folded(_) if open => (Icon::CaretDown, p.muted, 0.7),
        ItemKind::Folded(_) => (Icon::CaretRight, p.muted, 0.7),
        ItemKind::NoHandler => (Icon::Warn, p.muted, 0.9),
    }
}

/// An item row: grid 20 | 1fr | 76, padding 5 0 5 4, a dashed bottom rule;
/// the hot row on `hi_bg` with its name in `label`, a duplicate on `bad_bg`.
fn item_row(ui: &mut Ui, item: &Item, h: f32, hot: bool, child: bool, open: bool) -> ItemOut {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let clickable = item.loc.is_some() || matches!(item.kind, ItemKind::Folded(_));
    let sense = if clickable { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), sense);
    if !ui.is_rect_visible(rect) {
        return ItemOut { response, truncated: false };
    }
    let bad = item.kind == ItemKind::Duplicate;
    let fill = if hot {
        Some(p.hi_bg)
    } else if bad {
        Some(p.bad_bg)
    } else if clickable && response.hovered() {
        Some(p.raised)
    } else {
        None
    };
    let painter = ui.painter();
    if let Some(fill) = fill {
        painter.rect_filled(rect, 0.0, fill);
    }
    // Phosphor's inverted highlight: every glyph in hi_ink.
    let ink = hot.then(|| wb::table::row_ink(wb::table::RowState::Hot, &p)).flatten();
    let (icon, icon_color, k) = item_icon(item.kind, open, &p);
    let name_color = ink.unwrap_or(match item.kind {
        _ if hot => p.label,
        ItemKind::Duplicate => p.error,
        ItemKind::NoHandler => p.muted,
        _ => p.ink,
    });
    let muted = ink.unwrap_or(p.muted);
    let left = rect.left() + 4.0 * s;
    let icon_w = 20.0 * s;
    let line_w = wb::metrics::text_w(ui, 76.0, true);
    let indent = if child { 12.0 * s } else { 0.0 };
    // Icon: about the size of the text, centred in its column.
    let size = 11.0 * s * k;
    let icon_rect = Rect::from_center_size(pos2(left + 5.0 * s + indent, rect.center().y), vec2(size, size));
    icons::paint(painter, icon_rect, icon, ink.unwrap_or(icon_color));
    // Name (Mono bold) and detail (muted), cut with "…".
    let name_x = left + icon_w + indent;
    let name_w = (rect.right() - line_w - name_x - 6.0 * s).max(10.0);
    let name_font = text::font_weighted(ui, TypeRole::Mono, Weight::Bold);
    let detail = if item.detail.is_empty() { String::new() } else { format!(" {}", item.detail) };
    let runs = [
        (item.name.as_str(), text::format_with(name_font, TypeRole::Mono, name_color)),
        // Body-size text without its line height, so both runs share a baseline.
        (detail.as_str(), text::format_with(text::font(ui, TypeRole::Body), TypeRole::Mono, muted)),
    ];
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::truncate_at_width(name_w));
    laid.paint(painter, pos2(name_x, rect.center().y - laid.size().y / 2.0), name_color);
    // The footer speaks of cut names: a cut detail alone does not count.
    let name_only = text::layout_glyphs(ui.ctx(), &runs[..1], TextWrapping::no_max_width());
    let truncated = laid.galley.elided && name_only.size().x > name_w;
    // Line, right-aligned in its column.
    if !item.line_text.is_empty() {
        let line = text::glyph_text(ui, TypeRole::MonoSmall, &item.line_text, muted, TextWrapping::no_max_width());
        line.paint(painter, pos2(rect.right() - line.size().x, rect.center().y - line.size().y / 2.0), muted);
    }
    wb::table::dashed_rule(painter, rect.bottom(), rect.x_range(), p.dashed);
    wb::focus::ring(ui, &response);
    let response =
        if laid.galley.elided { response.on_hover_text(format!("{}{}", item.name, detail)) } else { response };
    let response = if clickable { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    ItemOut { response, truncated }
}

/// The empty state: a dashed box with the two centred lines.
fn empty_state(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((16.0 * s).round() as i8, (18.0 * s).round() as i8);
    let response = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
        ui.with_layout(egui::Layout::top_down(Align::Center), |ui| {
            let plain = text::format(ui, TypeRole::Body13, p.body);
            let mono = text::format_with(text::font(ui, TypeRole::Input), TypeRole::Body13, p.body);
            let mut job = LayoutJob::default();
            job.append(EMPTY_TITLE, 0.0, plain.clone());
            job.append("\n", 0.0, plain.clone());
            for (run, is_mono) in EMPTY_RUNS {
                job.append(run, 0.0, if is_mono { mono.clone() } else { plain.clone() });
            }
            ui.add(egui::Label::new(job).wrap());
        });
    });
    wb::table::dashed_rect(ui.painter(), response.response.rect.shrink(0.5), Stroke::new(1.0, p.border));
}
