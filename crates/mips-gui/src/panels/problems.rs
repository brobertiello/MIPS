//! Write dock Problems tab: errors, warnings and lints with their quick fixes (WA §4.3).
//!
//! The list is `doc.problems()` (live checking, PLAN R31). Cards list the
//! errors, then the warnings, each in source order; above [`GROUP_ABOVE`]
//! problems they group by message (×N, `lines a – b`), and every delay-slot
//! hint is always one card. A card's
//! location and body jump to the editor with the diagnostic's token
//! selected; its fix line applies the quick fix as one undo step.

#[cfg(test)]
mod tests;

use super::{Action, BadgeMark, EditorSelect, PanelCtx, Tab, TabBadge};
use crate::build_report::{LintKind, Problem, ProblemFix, ProblemView};
use crate::document::Document;
use crate::panels::editor::edits::{TextEditOp, apply_edits};
use crate::panels::editor::ops::diagnostic_span;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::text::{self, Weight};
use crate::wb::{self, Icon, Role, TypeRole, icons, menu, metrics};
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Margin, Popup, Rect, Response, ScrollArea, Sense, Stroke,
    StrokeKind, TextWrapMode, Ui, UiBuilder, pos2, vec2,
};
use mips_core::{Severity, SourceLoc};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Above this many problems the cards group by message.
pub const GROUP_ABOVE: usize = 50;
/// Locations listed under an expanded group.
pub const GROUP_LIST_MAX: usize = 50;
/// Cards drawn at most per frame.
pub const CARD_CAP: usize = 300;
/// The "start with the first error" tip shows from this many errors.
pub const TIP_ERRORS: usize = 10;
/// How long a card flashes after `nav.problems_focus` (seconds).
pub const FLASH_SECS: f64 = 1.5;

/// The footer (verbatim, WA §4.3).
pub const FOOTER: &str =
    "Errors block Assemble; warnings don\u{2019}t. Delay-slot hints appear only here, while you write.";
/// The tip (verbatim; the middle run is bold).
pub const TIP: [&str; 3] =
    ["Start with the ", "first", " error \u{2014} one typo often causes dozens of follow-on errors below it."];
/// The empty state's title and text (verbatim).
pub const EMPTY_TITLE: &str = "No problems";
pub const EMPTY_TEXT: &str = "Checked as you type. Errors and warnings will show up here.";
/// Why a fix that edits the source does nothing while the program runs (the
/// editor's own lock text).
pub const LOCKED_HINT: &str = "Editing is locked while the program runs. Pause (F6) first.";

/// How the cards are ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// One card per problem (delay-slot hints together): errors, then warnings, in source order.
    Source,
    /// One card per message (×N), errors first.
    ByMessage,
}

/// One card: problems that share it, as indices into `ProblemView::problems`
/// (in source order).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub severity: Severity,
    pub members: Vec<usize>,
}

/// What a card's fix line does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixAction {
    /// Edit the document (one undo step).
    Edit(Vec<TextEditOp>),
    /// Open an included file at a line.
    Open(SourceLoc),
}

/// The order the cards take when the user has not chosen one.
pub fn auto_order(view: &ProblemView) -> Order {
    if view.problems.len() > GROUP_ABOVE { Order::ByMessage } else { Order::Source }
}

fn is_delay_slot(p: &Problem) -> bool {
    p.lint == Some(LintKind::DelaySlot)
}

/// The cards of `view` in `order`, showing only `filter`'s severity when set.
pub fn cards(view: &ProblemView, order: Order, filter: Option<Severity>) -> Vec<Card> {
    let shown = view.problems.iter().enumerate().filter(|(_, p)| filter.is_none_or(|s| s == p.severity));
    let mut cards: Vec<Card> = Vec::new();
    match order {
        Order::Source => {
            let mut delay: Option<usize> = None;
            for (i, p) in shown {
                if is_delay_slot(p) {
                    if let Some(c) = delay {
                        cards[c].members.push(i);
                        continue;
                    }
                    delay = Some(cards.len());
                }
                cards.push(Card { severity: p.severity, members: vec![i] });
            }
            // Errors first, as on the boards (DockWriteProblems).
            cards.sort_by_key(|c| (c.severity != Severity::Error, c.members[0]));
        }
        Order::ByMessage => {
            let mut index: HashMap<(Severity, &str), usize> = HashMap::new();
            for (i, p) in shown {
                let key = (p.severity, if is_delay_slot(p) { "\0delay-slot" } else { p.text.as_str() });
                match index.get(&key) {
                    Some(&c) => cards[c].members.push(i),
                    None => {
                        index.insert(key, cards.len());
                        cards.push(Card { severity: p.severity, members: vec![i] });
                    }
                }
            }
            cards.sort_by_key(|c| (c.severity != Severity::Error, c.members[0]));
        }
    }
    cards
}

/// The names of the build's files (index = `SourceLoc::file`).
pub fn file_names(doc: &Document, view: &ProblemView) -> Vec<String> {
    let files = if view.from_live {
        doc.live.files.as_slice()
    } else {
        doc.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice())
    };
    files.iter().map(|f| f.name.clone()).collect()
}

fn file_name(names: &[String], file: u16) -> String {
    names.get(usize::from(file)).cloned().unwrap_or_else(|| format!("file {file}"))
}

fn g(n: impl Into<u64>) -> String {
    group_thousands(n.into())
}

/// The index of the first error in `view` (source order).
pub fn first_error(view: &ProblemView) -> Option<usize> {
    view.problems.iter().position(|p| p.severity == Severity::Error)
}

/// A card's location link: `line 24`, `line 1,186 (first)`, `lines 12 – 1,840`,
/// `macros.asm:88`, `macros.asm:88 · used on 173 lines`.
pub fn location(card: &Card, view: &ProblemView, names: &[String]) -> String {
    let probs: Vec<&Problem> = card.members.iter().map(|&i| &view.problems[i]).collect();
    let first = probs[0];
    if probs.len() == 1 {
        let base = if first.loc.file == 0 {
            format!("line {}", g(first.loc.line))
        } else {
            format!("{}:{}", file_name(names, first.loc.file), g(first.loc.line))
        };
        let is_first = view.errors >= TIP_ERRORS && first_error(view) == Some(card.members[0]);
        return if is_first { format!("{base} (first)") } else { base };
    }
    if first.loc.file != 0 && probs.iter().all(|p| p.loc == first.loc) {
        return format!(
            "{}:{} \u{b7} used on {} lines",
            file_name(names, first.loc.file),
            g(first.loc.line),
            g(probs.len() as u64)
        );
    }
    // A group spread over several files gives the lines of the document
    // (or, without any there, of the first file): line numbers of different
    // files never share one range.
    let file = if probs.iter().any(|p| p.loc.file == 0) { 0 } else { first.loc.file };
    let lines = probs.iter().filter(|p| p.loc.file == file).map(|p| p.loc.line);
    let (a, b) = lines.fold((u32::MAX, 0), |(a, b), l| (a.min(l), b.max(l)));
    let prefix = if file != 0 { format!("{}:", file_name(names, file)) } else { String::new() };
    match (a == b, prefix.is_empty()) {
        (true, true) => format!("line {}", g(a)),
        (true, false) => format!("{prefix}{}", g(a)),
        (false, true) => format!("lines {} \u{2013} {}", g(a), g(b)),
        (false, false) => format!("{prefix}{} \u{2013} {}", g(a), g(b)),
    }
}

fn edit_op(q: &crate::build_report::QuickFix) -> TextEditOp {
    TextEditOp { line: q.loc.line, chars: q.chars.clone(), replacement: q.replacement.clone() }
}

/// A card's fix line and what clicking it does (`None`: plain text).
pub fn fix_line(card: &Card, view: &ProblemView, names: &[String]) -> Option<(String, Option<FixAction>)> {
    let first = &view.problems[card.members[0]];
    match first.fix.as_ref()? {
        ProblemFix::Quick(q) => {
            Some((format!("Quick fix: change to {}", q.replacement), Some(FixAction::Edit(vec![edit_op(q)]))))
        }
        ProblemFix::FixAll(q) => {
            let mut ops: Vec<TextEditOp> = Vec::new();
            for p in view.problems.iter().filter(|p| p.text == first.text) {
                if let Some(ProblemFix::FixAll(f)) = &p.fix
                    && f.replacement == q.replacement
                {
                    let op = edit_op(f);
                    if !ops.iter().any(|o| o.line == op.line && o.chars == op.chars) {
                        ops.push(op);
                    }
                }
            }
            Some((format!("Fix all {} at once", g(q.count as u64)), Some(FixAction::Edit(ops))))
        }
        ProblemFix::OpenFile(loc) => {
            Some((format!("Open {}:{}", file_name(names, loc.file), g(loc.line)), Some(FixAction::Open(*loc))))
        }
        ProblemFix::Text(t) => Some((t.clone(), None)),
    }
}

/// The note right of the chips: `checked as you type` or `from the last assemble ({hh:mm})`.
pub fn source_note(view: &ProblemView) -> String {
    if view.from_live {
        return "checked as you type".to_string();
    }
    match view.checked_at.and_then(crate::clock::hh_mm) {
        Some(t) => format!("from the last assemble ({t})"),
        None => "from the last assemble".to_string(),
    }
}

/// The grouped footer (verbatim pattern).
pub fn grouped_footer(groups: usize, problems: usize) -> String {
    format!(
        "Showing {} group{} ({} problems). Only the first 50 per group are listed \u{2014} fix the first error and re-check.",
        g(groups as u64),
        if groups == 1 { "" } else { "s" },
        g(problems as u64)
    )
}

/// `1 error`, `212 errors`.
pub fn count_text(n: usize, one: &str) -> String {
    format!("{} {one}{}", g(n as u64), if n == 1 { "" } else { "s" })
}

/// The tab badge: the count of errors and warnings, marked while there are errors.
pub fn badge_for(view: &ProblemView) -> Option<TabBadge> {
    let n = view.errors + view.warnings;
    (n > 0).then(|| TabBadge { text: Some(g(n as u64)), mark: (view.errors > 0).then_some(BadgeMark::Error) })
}

/// Where clicking a problem goes: the editor line with the diagnostic's
/// token selected, or the included file.
pub fn goto(p: &Problem, doc_text: &str) -> Result<EditorSelect, SourceLoc> {
    if p.loc.file != 0 {
        return Err(p.loc);
    }
    let line = doc_text.split('\n').nth((p.loc.line as usize).saturating_sub(1)).unwrap_or("");
    let line = line.strip_suffix('\r').unwrap_or(line);
    let span = diagnostic_span(line, p.column);
    Ok(EditorSelect { loc: p.loc, column: span.start as u32 + 1, len: span.len() as u32 })
}

/// Text that sits on the panel in the highlight colour (`hi_ink`; Phosphor's
/// `hi_ink` is the dark ink of its inverted fills, so it takes `label`).
fn hi_text(p: &Palette) -> Color32 {
    if p.is_phosphor() { p.label } else { p.hi_ink }
}

/// The Problems tab of the Write dock.
#[derive(Debug, Default)]
pub struct ProblemsPanel {
    /// Show only this severity (a chip was clicked).
    filter: Option<Severity>,
    /// The order the user picked from the menu (`None`: [`auto_order`]).
    order: Option<Order>,
    /// Groups whose locations are listed (by severity and message).
    expanded: HashSet<(bool, String)>,
    /// The problem to flash, and when it started.
    flash: Option<(SourceLoc, f64)>,
    /// The problem to scroll to.
    scroll_to: Option<SourceLoc>,
}

/// What a card asked for this frame.
enum CardClick {
    Goto(usize),
    Fix(FixAction),
    Toggle,
}

impl ProblemsPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The severity shown alone, if a chip filters the list.
    #[cfg(test)]
    pub fn filter(&self) -> Option<Severity> {
        self.filter
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let view = cx.doc.problems();
        let now = ui.input(|i| i.time);
        if let Some(loc) = cx.nav.problems_focus.take() {
            self.flash = Some((loc, now));
            self.scroll_to = Some(loc);
            if let Some(p) = view.problems.iter().find(|p| p.loc == loc)
                && self.filter.is_some_and(|f| f != p.severity)
            {
                self.filter = None;
            }
        }
        // A chip filter whose kind has gone (fixed, or a new document) would
        // hide everything, with its chip no longer clickable: drop it.
        if self.filter.is_some_and(|f| !view.problems.iter().any(|p| p.severity == f)) {
            self.filter = None;
        }
        let s = metrics(ui).s;
        let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0 * s);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            if view.problems.is_empty() {
                empty_state(ui);
                return;
            }
            self.body(ui, cx, &view, now);
        });
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &Arc<ProblemView>, now: f64) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let names = file_names(cx.doc, view);
        let grouping = view.problems.len() > GROUP_ABOVE;
        // The menu's choice applies while the list is long enough to group.
        let order = self.order.filter(|_| grouping).unwrap_or_else(|| auto_order(view));
        self.header(ui, view, grouping, order);
        if view.errors >= TIP_ERRORS {
            tip(ui);
        }
        let cards = cards(view, order, self.filter);
        // Fixes that edit the source wait while the program runs, like the editor.
        let editable = !cx.run.running;
        let mut clicked: Option<CardClick> = None;
        let mut clicked_card = 0;
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0 * s);
            for (n, card) in cards.iter().take(CARD_CAP).enumerate() {
                if let Some(c) = self.card(ui, view, card, &names, now, editable) {
                    clicked = Some(c);
                    clicked_card = n;
                }
            }
            if cards.len() > CARD_CAP {
                let more = format!("\u{2026} and {} more", g((cards.len() - CARD_CAP) as u64));
                text::label_with_glyphs(ui, TypeRole::Ui, &more, p.muted);
            }
            let (footer, color) = if order == Order::ByMessage {
                (grouped_footer(cards.len(), view.problems.len()), hi_text(&p))
            } else {
                (FOOTER.to_string(), p.muted)
            };
            text::label_with_glyphs(ui, TypeRole::Ui, &footer, color);
        });
        match clicked {
            Some(CardClick::Goto(i)) => match goto(&view.problems[i], &cx.doc.text) {
                Ok(select) => {
                    cx.nav.editor_select = Some(select);
                    cx.act(Action::Focus(Tab::Editor));
                }
                Err(loc) => cx.act(Action::GotoSource(loc)),
            },
            Some(CardClick::Fix(FixAction::Edit(ops))) if editable => {
                let _ = apply_edits(ui.ctx(), cx.doc, &ops);
            }
            Some(CardClick::Fix(FixAction::Edit(_))) => {}
            Some(CardClick::Fix(FixAction::Open(loc))) => cx.act(Action::GotoSource(loc)),
            Some(CardClick::Toggle) => {
                let key = card_key(&cards[clicked_card], view);
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
            }
            None => {}
        }
        self.scroll_to = None;
        if let Some((_, start)) = self.flash {
            if now - start > FLASH_SECS {
                self.flash = None;
            } else {
                ui.ctx().request_repaint();
            }
        }
    }

    /// The chips, and the note or the order menu on the right.
    fn header(&mut self, ui: &mut Ui, view: &ProblemView, grouping: bool, order: Order) {
        let p = palette(ui);
        let s = metrics(ui).s;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            let kinds = [
                (Severity::Error, count_text(view.errors, "error"), p.error, view.errors),
                (Severity::Warning, count_text(view.warnings, "warning"), p.warn, view.warnings),
            ];
            for (severity, label, color, n) in kinds {
                let on = self.filter.is_none_or(|f| f == severity);
                let response = filter_chip(ui, &label, color, on, n > 0);
                if response.clicked() {
                    self.filter = if self.filter == Some(severity) { None } else { Some(severity) };
                }
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                if grouping {
                    let label =
                        if order == Order::ByMessage { "grouped by message \u{25be}" } else { "source order \u{25be}" };
                    let response = text::label_with_glyphs(ui, TypeRole::Ui, label, p.muted)
                        .interact(Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand);
                    wb::focus::ring(ui, &response);
                    Popup::menu(&response).frame(menu::menu_frame(&p)).show(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let by =
                            menu::item(ui, menu::MenuItem::new("Group by message").check(order == Order::ByMessage));
                        if by.clicked() {
                            self.order = Some(Order::ByMessage);
                        }
                        let source = menu::item(ui, menu::MenuItem::new("Source order").check(order == Order::Source));
                        if source.clicked() {
                            self.order = Some(Order::Source);
                        }
                    });
                } else {
                    text::label_with_glyphs(ui, TypeRole::Ui, &source_note(view), p.muted);
                }
            });
        });
    }

    /// One card; returns what was clicked in it. `editable`: a fix that edits
    /// the source is a link (otherwise plain text with the lock's reason).
    fn card(
        &self,
        ui: &mut Ui,
        view: &ProblemView,
        card: &Card,
        names: &[String],
        now: f64,
        editable: bool,
    ) -> Option<CardClick> {
        let p = palette(ui);
        let s = metrics(ui).s;
        let first = &view.problems[card.members[0]];
        let color = if card.severity == Severity::Error { p.error } else { p.warn };
        let flash = self.flash.filter(|(loc, _)| card.members.iter().any(|&i| view.problems[i].loc == *loc));
        let fill = match flash {
            Some((_, start)) => {
                let k = (1.0 - (now - start) / FLASH_SECS).clamp(0.0, 1.0) as f32;
                let tint = if p.is_phosphor() { p.raised } else { p.hi_bg };
                p.panel.lerp_to_gamma(tint, k)
            }
            None => Color32::TRANSPARENT,
        };
        let bar = wb::CARD_BAR_W * s;
        let margin = Margin {
            left: (bar + 10.0 * s).round() as i8,
            right: (10.0 * s).round() as i8,
            top: (8.0 * s).round() as i8,
            bottom: (8.0 * s).round() as i8,
        };
        let key = card_key(card, view);
        let expanded = card.members.len() > 1 && self.expanded.contains(&key);
        let mut clicked = None;
        let id = Id::new(("problem-card", card.severity == Severity::Error, card.members[0]));
        let response = ui
            .scope_builder(UiBuilder::new().id_salt(id).sense(Sense::click()), |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, p.border))
                    .corner_radius(p.btn_radius)
                    .inner_margin(margin)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = vec2(0.0, 4.0 * s);
                        if let Some(c) = first_row(ui, card, view, names, color, id) {
                            clicked = Some(c);
                        }
                        text::label_with_glyphs(ui, TypeRole::Body13, &first.text, p.ink);
                        if !first.source_line.is_empty() {
                            source_box(ui, &first.source_line);
                        }
                        if expanded && let Some(i) = locations(ui, card, view, names, id) {
                            clicked = Some(CardClick::Goto(i));
                        }
                        if let Some((text, action)) = fix_line(card, view, names) {
                            let response = text::label_with_glyphs(ui, TypeRole::Ui, &text, p.body);
                            let locked = !editable && matches!(action, Some(FixAction::Edit(_)));
                            if locked {
                                let _ = ui
                                    .interact(response.rect, id.with("fix"), Sense::hover())
                                    .on_hover_text(LOCKED_HINT);
                            } else if let Some(action) = action {
                                let link = ui
                                    .interact(response.rect, id.with("fix"), Sense::click())
                                    .on_hover_cursor(CursorIcon::PointingHand);
                                wb::focus::ring(ui, &link);
                                if link.hovered() {
                                    let y = response.rect.bottom() - 1.0;
                                    ui.painter().hline(response.rect.x_range(), y, Stroke::new(1.0, p.body));
                                }
                                if link.clicked() {
                                    clicked = Some(CardClick::Fix(action));
                                }
                            }
                        }
                    })
            })
            .response;
        let rect = response.rect;
        let r = p.btn_radius;
        let bar_rect = Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom()));
        ui.painter().rect_filled(bar_rect, CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, color);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        wb::focus::ring(ui, &response);
        if self.scroll_to.is_some_and(|loc| card.members.iter().any(|&i| view.problems[i].loc == loc)) {
            ui.scroll_to_rect(rect, Some(Align::Center));
        }
        if clicked.is_none() && response.clicked() {
            clicked = Some(CardClick::Goto(card.members[0]));
        }
        clicked
    }

    /// The tab's badge: `Problems · N`, marked while there are errors.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        badge_for(&cx.doc.problems())
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

/// The key that keeps a group expanded across frames.
fn card_key(card: &Card, view: &ProblemView) -> (bool, String) {
    let first = &view.problems[card.members[0]];
    let text = if is_delay_slot(first) { "\0delay-slot".to_string() } else { first.text.clone() };
    (card.severity == Severity::Error, text)
}

/// A filter chip: padding 2 × 8, 1 px border and 600 text in the kind's
/// colour; `cell_border` and `muted` while the other kind is shown alone.
fn filter_chip(ui: &mut Ui, label: &str, color: Color32, on: bool, enabled: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let (line, ink) = if on { (color, color) } else { (p.cell_border, p.muted) };
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[(label, text::format_with(font, TypeRole::Ui, ink))],
        TextWrapping::no_max_width(),
    );
    let size = laid.size() + vec2(16.0 * s + 2.0, 4.0 * s + 2.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let fill = if enabled && response.hovered() { p.btn_hover } else { p.panel };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), fill, Stroke::new(1.0, line), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, ink);
        wb::focus::ring(ui, &response);
    }
    response.on_hover_text(if on { "Show only these" } else { "Show every problem" })
}

/// Row 1 of a card: kind, location link, count.
fn first_row(
    ui: &mut Ui,
    card: &Card,
    view: &ProblemView,
    names: &[String],
    color: Color32,
    id: Id,
) -> Option<CardClick> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let kind = if card.severity == Severity::Error { "Error" } else { "Warning" };
    let kind_font = text::font_weighted(ui, TypeRole::Ui, Weight::Bold);
    let kind = text::layout_glyphs(
        ui.ctx(),
        &[(kind, text::format_with(kind_font, TypeRole::Ui, color))],
        TextWrapping::no_max_width(),
    );
    let count = (card.members.len() > 1).then(|| {
        let font = text::font_weighted(ui, TypeRole::CodeHint, Weight::SemiBold);
        let label = format!("\u{d7}{}", g(card.members.len() as u64));
        text::layout_glyphs(
            ui.ctx(),
            &[(&label, text::format_with(font, TypeRole::CodeHint, color))],
            TextWrapping::no_max_width(),
        )
    });
    let gap = 8.0 * s;
    let count_w = count.as_ref().map_or(0.0, |c| c.size().x + gap);
    let loc_w = (width - kind.size().x - gap - count_w).max(10.0);
    let loc_text = location(card, view, names);
    let loc = text::layout_glyphs(
        ui.ctx(),
        &[(&loc_text, text::format(ui, TypeRole::CodeHint, p.accent))],
        TextWrapping::truncate_at_width(loc_w),
    );
    let h = kind.size().y.max(loc.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let painter = ui.painter();
    let mid = rect.center().y;
    kind.paint(painter, pos2(rect.left(), mid - kind.size().y / 2.0), color);
    let loc_pos = pos2(rect.left() + kind.size().x + gap, mid - loc.size().y / 2.0);
    loc.paint(painter, loc_pos, p.accent);
    let loc_rect = Rect::from_min_size(loc_pos, loc.size());
    painter.hline(loc_rect.x_range(), loc_rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
    let mut clicked = None;
    let mut link = ui.interact(loc_rect, id.with("loc"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    wb::focus::ring(ui, &link);
    if loc.galley.elided {
        link = link.on_hover_text(loc_text.as_str());
    }
    if link.clicked() {
        clicked = Some(CardClick::Goto(card.members[0]));
    }
    if let Some(count) = count {
        let pos = pos2(rect.right() - count.size().x, mid - count.size().y / 2.0);
        count.paint(ui.painter(), pos, color);
        let toggle = ui
            .interact(Rect::from_min_size(pos, count.size()), id.with("count"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Show or hide where it happens");
        wb::focus::ring(ui, &toggle);
        if toggle.clicked() {
            clicked = Some(CardClick::Toggle);
        }
    }
    clicked
}

/// Row 3: the source line in Mono 12 on `raised`, padding 4 × 8, cut with "…".
fn source_box(ui: &mut Ui, line: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let pad = vec2(8.0 * s, 4.0 * s);
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[(line, text::format(ui, TypeRole::CodeHint, p.ink))],
        TextWrapping::truncate_at_width((width - 2.0 * pad.x).max(10.0)),
    );
    let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius.min(2)), p.raised);
    laid.paint(ui.painter(), rect.min + pad, p.ink);
    if laid.galley.elided {
        response.on_hover_text(line);
    }
}

/// The locations of an expanded group (at most [`GROUP_LIST_MAX`]); returns the clicked problem.
fn locations(ui: &mut Ui, card: &Card, view: &ProblemView, names: &[String], id: Id) -> Option<usize> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0 * s, 2.0 * s);
        for &i in card.members.iter().take(GROUP_LIST_MAX) {
            let pr = &view.problems[i];
            let label = if pr.loc.file == 0 {
                format!("line {}", g(pr.loc.line))
            } else {
                format!("{}:{}", file_name(names, pr.loc.file), g(pr.loc.line))
            };
            let laid = text::glyph_text(ui, TypeRole::CodeHint, &label, p.accent, TextWrapping::no_max_width());
            let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), rect.min, p.accent);
            let link = ui.interact(rect, id.with(("at", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            wb::focus::ring(ui, &link);
            if link.hovered() {
                ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
            }
            if link.clicked() {
                clicked = Some(i);
            }
        }
        if card.members.len() > GROUP_LIST_MAX {
            let more = format!("+{} more", g((card.members.len() - GROUP_LIST_MAX) as u64));
            text::label_with_glyphs(ui, TypeRole::Ui, &more, p.muted);
        }
    });
    clicked
}

/// The tip: `hi_bg`, a 4 px `label` bar, padding 8 × 10, Body in `hi_ink` with "first" bold.
fn tip(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let role = Role::Hi.colors(&p);
    let bar = wb::CARD_BAR_W * s;
    let margin = Margin {
        left: (bar + 10.0 * s).round() as i8,
        right: (10.0 * s).round() as i8,
        top: (8.0 * s).round() as i8,
        bottom: (8.0 * s).round() as i8,
    };
    let response = egui::Frame::new().fill(role.bg).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let plain = text::format(ui, TypeRole::Body, role.ink);
        let bold = text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, role.ink);
        let laid = text::layout_glyphs(
            ui.ctx(),
            &[(TIP[0], plain.clone()), (TIP[1], bold), (TIP[2], plain)],
            TextWrapping::wrap_at_width(ui.available_width()),
        );
        let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), rect.min, role.ink);
    });
    let rect = response.response.rect;
    ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, role.line);
}

/// The empty state: a 2 px `ok` box with a painted ✓, "No problems" and the note.
fn empty_state(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((16.0 * s).round() as i8, (18.0 * s).round() as i8);
    egui::Frame::new().stroke(Stroke::new(2.0, p.ok)).corner_radius(p.btn_radius).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0 * s;
            icons::inline(ui, Icon::CheckRound, 22.0 * s, p.ok);
            let bold =
                text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::Bold), TypeRole::Body13, p.ink);
            let mut title = LayoutJob::default();
            title.append(EMPTY_TITLE, 0.0, bold);
            ui.add(egui::Label::new(title).wrap());
            ui.add(egui::Label::new(text::job(ui, TypeRole::Body13, EMPTY_TEXT, p.body)).wrap());
        });
    });
}
