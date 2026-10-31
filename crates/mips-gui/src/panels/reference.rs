//! Built-in MIPS reference browser: the content of the Reference window
//! (Help ▸ Reference, WN §11, WA §8).
//!
//! Three parts, drawn separately so the window can put the first two in its
//! title bar ([`ReferenceBrowser::tabs_ui`], [`ReferenceBrowser::search_ui`])
//! and the rest in its body ([`ReferenceBrowser::body`]):
//!
//! * the segmented tabs `Topics | Instructions | Pseudo | Directives |
//!   Syscalls` (1 px `ink` borders, the selected one `primary_bg`), which
//!   choose the list on the left; while searching each shows its match count;
//! * the search field (`Search everything…`) with Back / Forward (‹ ›,
//!   Alt+Left / Alt+Right);
//! * the 270 px navigation list (Topics numbered 1–19, the other tabs
//!   grouped under section titles; one flat list of matches while
//!   searching, Enter opens the best one) beside the page (breadcrumb
//!   `{Tab} ▸ {i} of {n}` with a `‹ Back` link, the title, the body).
//!
//! Registers and Exceptions have no tab of their own: they are listed under
//! Topics, after the numbered topics (WA §8). Other panels open pages by
//! setting `nav.reference` (see [`RefTarget`]), which [`ReferenceBrowser::ui`]
//! and [`ReferenceBrowser::body`] consume.

pub mod dock;
pub mod highlight;
pub mod index;
pub mod isa_info;
pub mod markdown;
pub mod pages;
#[cfg(test)]
mod sweep_shots;
#[cfg(test)]
pub mod test_support;
#[cfg(test)]
mod tests;
pub mod widgets;

use super::{Action, PanelCtx, RefTarget};
use crate::theme::{Palette, palette};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::tabs::{SegStyle, seg_look};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Icon, TypeRole, focus, icons, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Id, Key, Layout, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use index::{Entry, Group, Page, RefIndex, Resolved, entry_kind};
use pages::Go;
use widgets::font_px;

/// Pages remembered for Back.
const HISTORY_LIMIT: usize = 100;

/// Frames during which the navigation list keeps scrolling to the selected
/// entry (long enough for the list to settle after a tab change).
const REVEAL_FRAMES: u8 = 12;

/// The search field's placeholder (verbatim, WN §11).
pub const SEARCH_HINT: &str = "Search everything\u{2026}";

/// Width of the navigation list (board px).
pub const NAV_W: f32 = 270.0;
/// Height of a navigation row (board px).
pub const ROW_H: f32 = 33.0;
/// Padding of the page (board px: 22 top and bottom, 34 at the sides).
pub const PAGE_PAD: [f32; 2] = [34.0, 22.0];
/// Height of the search field (board px).
pub const SEARCH_H: f32 = 30.0;

/// The segmented tabs of the Reference window (WN §11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RefTab {
    #[default]
    Topics,
    Instructions,
    Pseudo,
    Directives,
    Syscalls,
}

impl RefTab {
    /// Every tab, in display order.
    pub const ALL: [RefTab; 5] =
        [RefTab::Topics, RefTab::Instructions, RefTab::Pseudo, RefTab::Directives, RefTab::Syscalls];

    /// The segment's text (verbatim).
    pub fn label(self) -> &'static str {
        match self {
            RefTab::Topics => "Topics",
            RefTab::Instructions => "Instructions",
            RefTab::Pseudo => "Pseudo",
            RefTab::Directives => "Directives",
            RefTab::Syscalls => "Syscalls",
        }
    }

    /// The tab that lists a group (Registers and Exceptions go under Topics).
    pub fn of(group: Group) -> RefTab {
        match group {
            Group::Topics | Group::Registers | Group::Exceptions => RefTab::Topics,
            Group::Instructions => RefTab::Instructions,
            Group::Pseudo => RefTab::Pseudo,
            Group::Directives => RefTab::Directives,
            Group::Syscalls => RefTab::Syscalls,
        }
    }
}

/// One row of the navigation list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavRow {
    /// A section title (instruction category, directive group, syscall range…).
    Section(String),
    /// An entry (index into `RefIndex::entries`) with its number (topics only).
    Entry { entry: usize, number: Option<usize> },
}

/// The section a directive is listed under.
pub fn directive_group(entry: &Entry) -> &'static str {
    let name = entry.title.as_str();
    if entry.summary.starts_with("Accepted and ignored") {
        "Ignored (compiler output)"
    } else if matches!(name, ".text" | ".data" | ".ktext" | ".kdata") {
        "Segments"
    } else if matches!(
        name,
        ".word" | ".half" | ".byte" | ".float" | ".double" | ".ascii" | ".asciiz" | ".asciz" | ".space" | ".align"
    ) {
        "Data"
    } else {
        "Symbols, macros and files"
    }
}

/// The section a syscall is listed under: its range of service numbers.
pub fn syscall_group(number: u32) -> &'static str {
    match number {
        0..=29 => "Console, files and exit \u{00b7} 1\u{2013}17",
        30..=49 => "Time, sound and random \u{00b7} 30\u{2013}44",
        _ => "Dialogs \u{00b7} 50\u{2013}59",
    }
}

/// The rows of `tab` when not searching: topics numbered 1–n (then
/// registers and exceptions), every other tab grouped under section titles.
pub fn tab_rows(index: &RefIndex, tab: RefTab) -> Vec<NavRow> {
    let mut rows = Vec::new();
    let section = |rows: &mut Vec<NavRow>, last: &mut Option<String>, title: String| {
        if last.as_deref() != Some(title.as_str()) {
            rows.push(NavRow::Section(title.clone()));
            *last = Some(title);
        }
    };
    let mut last: Option<String> = None;
    let of = |group: Group| index.entries.iter().enumerate().filter(move |(_, e)| e.group == group);
    match tab {
        RefTab::Topics => {
            for (n, (i, _)) in of(Group::Topics).enumerate() {
                rows.push(NavRow::Entry { entry: i, number: Some(n + 1) });
            }
            for (i, e) in of(Group::Registers) {
                section(&mut rows, &mut last, format!("{} registers", e.sub));
                rows.push(NavRow::Entry { entry: i, number: None });
            }
            for (i, _) in of(Group::Exceptions) {
                section(&mut rows, &mut last, "Exceptions".to_string());
                rows.push(NavRow::Entry { entry: i, number: None });
            }
        }
        RefTab::Instructions => {
            for (i, e) in of(Group::Instructions) {
                section(&mut rows, &mut last, e.sub.to_string());
                rows.push(NavRow::Entry { entry: i, number: None });
            }
        }
        RefTab::Pseudo => {
            for (i, _) in of(Group::Pseudo) {
                section(&mut rows, &mut last, Group::Pseudo.title().to_string());
                rows.push(NavRow::Entry { entry: i, number: None });
            }
        }
        RefTab::Directives => {
            // Grouped, each group in the order the docs list its directives.
            let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
            for (i, e) in of(Group::Directives) {
                let g = directive_group(e);
                match groups.iter_mut().find(|(name, _)| *name == g) {
                    Some((_, members)) => members.push(i),
                    None => groups.push((g, vec![i])),
                }
            }
            for (g, members) in groups {
                rows.push(NavRow::Section(g.to_string()));
                rows.extend(members.into_iter().map(|entry| NavRow::Entry { entry, number: None }));
            }
        }
        RefTab::Syscalls => {
            for (i, e) in of(Group::Syscalls) {
                let n = match e.page {
                    Page::Syscall(n) => n,
                    _ => 0,
                };
                section(&mut rows, &mut last, syscall_group(n).to_string());
                rows.push(NavRow::Entry { entry: i, number: None });
            }
        }
    }
    rows
}

/// The matches of a search, best first (ties in index order), limited to
/// `tab` when one is chosen.
pub fn search_rows(index: &RefIndex, scores: &[Option<u32>], tab: Option<RefTab>) -> Vec<NavRow> {
    let mut hits: Vec<(u32, usize)> = scores
        .iter()
        .enumerate()
        .filter(|&(i, _)| tab.is_none_or(|t| RefTab::of(index.entries[i].group) == t))
        .filter_map(|(i, s)| s.map(|s| (s, i)))
        .collect();
    index.rank(&mut hits);
    let topics: Vec<usize> = (0..index.entries.len()).filter(|&i| index.entries[i].group == Group::Topics).collect();
    hits.into_iter()
        .map(|(_, entry)| NavRow::Entry { entry, number: topics.iter().position(|&t| t == entry).map(|n| n + 1) })
        .collect()
}

/// How many matches each tab has.
pub fn match_counts(index: &RefIndex, scores: &[Option<u32>]) -> [usize; 5] {
    let mut counts = [0; 5];
    for (i, s) in scores.iter().enumerate() {
        if s.is_some() {
            let tab = RefTab::of(index.entries[i].group);
            counts[RefTab::ALL.iter().position(|&t| t == tab).unwrap_or(0)] += 1;
        }
    }
    counts
}

/// The breadcrumb of a page: `{Tab} ▸ {i} of {n}` (registers and exceptions
/// name their own group), `Reference` for pages without an entry.
pub fn breadcrumb(index: &RefIndex, page: &Page) -> String {
    let Some(at) = index.find(page) else { return "Reference".to_string() };
    let group = index.entries[at].group;
    let label = match group {
        Group::Registers | Group::Exceptions => group.title(),
        other => RefTab::of(other).label(),
    };
    let same: Vec<usize> = (0..index.entries.len()).filter(|&i| index.entries[i].group == group).collect();
    let i = same.iter().position(|&e| e == at).unwrap_or(0) + 1;
    format!("{label} \u{25b8} {i} of {}", same.len())
}

/// The reference browser: tabs, search, navigation list and pages.
pub struct ReferenceBrowser {
    /// Built on first use (it only depends on static data).
    index: Option<RefIndex>,
    state: BrowserState,
}

/// Navigation and search state.
#[derive(Default)]
struct BrowserState {
    page: Page,
    back: Vec<Page>,
    forward: Vec<Page>,
    search: String,
    /// Scores of every entry for `scores_for` (recomputed when the query changes).
    scores: Vec<Option<u32>>,
    scores_for: Option<String>,
    /// The tab whose list shows (when not searching).
    tab: RefTab,
    /// While searching: the tab the matches are limited to (`None`: all).
    search_tab: Option<RefTab>,
    /// Frames left in which to scroll the navigation list to the current page.
    reveal: u8,
    focus_search: bool,
    /// The search field had keyboard focus last frame.
    search_focused: bool,
    /// Scroll the page to this offset on the next frame.
    scroll_page: Option<f32>,
}

impl BrowserState {
    /// Open `page`, remembering the current one for Back; `reveal` also
    /// shows its tab and scrolls the list to it.
    fn go(&mut self, page: Page, reveal: bool) {
        if page != self.page {
            let previous = std::mem::replace(&mut self.page, page);
            self.back.push(previous);
            if self.back.len() > HISTORY_LIMIT {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        if reveal {
            self.reveal = REVEAL_FRAMES;
        }
    }

    fn go_back(&mut self) {
        if let Some(p) = self.back.pop() {
            self.forward.push(std::mem::replace(&mut self.page, p));
            self.reveal = REVEAL_FRAMES;
        }
    }

    fn go_forward(&mut self) {
        if let Some(p) = self.forward.pop() {
            self.back.push(std::mem::replace(&mut self.page, p));
            self.reveal = REVEAL_FRAMES;
        }
    }

    /// Search scores for the current query (`None` when not searching).
    fn refresh_scores(&mut self, index: &RefIndex) {
        let query = self.search.trim().to_string();
        if query.is_empty() {
            self.scores_for = None;
            self.scores.clear();
            self.search_tab = None;
        } else if self.scores_for.as_deref() != Some(query.as_str()) {
            if self.scores_for.is_none() {
                // A new search lists every tab's matches.
                self.search_tab = None;
            }
            self.scores = index.search(&query);
            self.scores_for = Some(query);
        }
    }

    fn searching(&self) -> bool {
        self.scores_for.is_some()
    }

    #[cfg(test)]
    fn match_count(&self) -> usize {
        self.scores.iter().filter(|s| s.is_some()).count()
    }

    /// Handle a navigation request from another panel.
    fn open_target(&mut self, index: &RefIndex, target: &RefTarget) {
        match index.resolve(target) {
            Resolved::Page(page) => {
                self.go(page, true);
            }
            Resolved::Search(text) => {
                self.search = text;
                self.refresh_scores(index);
                // Open a page only when the text names it (a mnemonic or its
                // start); a word that merely occurs in some description is
                // listed with the other matches, without jumping to an
                // unrelated page.
                if let Some(best) = index.named_match(&self.search) {
                    let page = index.entries[best].page.clone();
                    self.go(page, true);
                } else {
                    self.reveal = REVEAL_FRAMES;
                }
                self.focus_search = true;
            }
        }
    }

    /// The rows of the navigation list now.
    fn rows(&self, index: &RefIndex) -> Vec<NavRow> {
        if self.searching() { search_rows(index, &self.scores, self.search_tab) } else { tab_rows(index, self.tab) }
    }

    /// The selected segment: the browsed tab, or while searching the tab the
    /// matches are limited to.
    fn selected_tab(&self) -> Option<RefTab> {
        if self.searching() { self.search_tab } else { Some(self.tab) }
    }
}

impl Default for ReferenceBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceBrowser {
    /// A browser on the first topic (the index is built on first draw).
    pub fn new() -> Self {
        Self { index: None, state: BrowserState { page: Page::Topic(0), ..BrowserState::default() } }
    }

    /// The page shown.
    #[cfg(test)]
    pub fn page(&self) -> &Page {
        &self.state.page
    }

    /// The tab whose list shows (when not searching).
    #[cfg(test)]
    pub fn tab(&self) -> RefTab {
        self.state.tab
    }

    /// The search text.
    pub fn search_text(&self) -> &str {
        &self.state.search
    }

    /// Whether a search is active (the list shows matches).
    #[cfg(test)]
    pub fn searching(&self) -> bool {
        self.state.searching()
    }

    /// Empty the search field (the list shows the browsed tab again).
    pub fn clear_search(&mut self) {
        self.state.search.clear();
        let index = self.index.get_or_insert_with(RefIndex::build);
        self.state.refresh_scores(index);
        self.state.reveal = REVEAL_FRAMES;
    }

    /// Whether Back / Forward have somewhere to go.
    pub fn can_go(&self) -> (bool, bool) {
        (!self.state.back.is_empty(), !self.state.forward.is_empty())
    }

    /// Back to the previous page.
    pub fn go_back(&mut self) {
        self.state.go_back();
    }

    /// Forward again.
    pub fn go_forward(&mut self) {
        self.state.go_forward();
    }

    /// Choose the browsed tab (while searching: limit the matches to it).
    pub fn set_tab(&mut self, tab: RefTab) {
        if self.state.searching() {
            self.state.search_tab = Some(tab);
        } else {
            self.state.tab = tab;
        }
    }

    /// Open the page a target names (or search for it).
    pub fn open_target(&mut self, target: &RefTarget) {
        let index = self.index.get_or_insert_with(RefIndex::build);
        self.state.open_target(index, target);
    }

    /// Forget Back / Forward (the pages before the current one were never
    /// shown, e.g. a window opened straight at a target).
    pub fn forget_history(&mut self) {
        self.state.back.clear();
        self.state.forward.clear();
    }

    /// Focus the search field on the next frame.
    #[cfg(test)]
    pub fn focus_search(&mut self) {
        self.state.focus_search = true;
    }

    /// Scroll the page to `y` points from its top on the next frame.
    #[cfg(test)]
    pub fn scroll_page_to(&mut self, y: f32) {
        self.state.scroll_page = Some(y);
    }

    /// The panel on its own (theme audit, tests): a toolbar with the tabs on
    /// the left and the search on the right, then the body.
    #[cfg(test)]
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let s = metrics(ui).s;
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0 * s), Sense::hover());
        let inner = bar.shrink2(vec2(12.0 * s, 0.0));
        let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = 6.0 * s;
        let search_w =
            (inner.width() - self.tabs_width(ui) - 24.0 * s).clamp(80.0 * s, metrics::text_w(ui, 250.0, false));
        self.search_ui(&mut right, search_w);
        let tabs_right = right.min_rect().left() - 12.0 * s;
        let tabs_rect = Rect::from_min_max(inner.min, pos2(tabs_right.max(inner.left()), inner.bottom()));
        let mut left = ui.new_child(UiBuilder::new().max_rect(tabs_rect).layout(Layout::left_to_right(Align::Center)));
        left.set_clip_rect(tabs_rect.intersect(ui.clip_rect()));
        self.tabs_ui(&mut left);
        let p = palette(ui);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, p.rule.color));
        self.body(ui, cx);
    }

    /// The width the segmented tabs take.
    pub fn tabs_width(&mut self, ui: &Ui) -> f32 {
        let labels = self.tab_labels();
        let s = metrics(ui).s;
        labels.iter().map(|l| seg_text(ui, l).size().x + 24.0 * s).sum()
    }

    /// The segment texts (with match counts while searching).
    fn tab_labels(&mut self) -> Vec<String> {
        let index = self.index.get_or_insert_with(RefIndex::build);
        self.state.refresh_scores(index);
        if self.state.searching() {
            let counts = match_counts(index, &self.state.scores);
            RefTab::ALL.iter().zip(counts).map(|(t, n)| format!("{} {n}", t.label())).collect()
        } else {
            RefTab::ALL.iter().map(|t| t.label().to_string()).collect()
        }
    }

    /// The segmented tabs (`Topics | Instructions | Pseudo | Directives |
    /// Syscalls`): padding 4 × 12, Sans 12.5, 1 px `ink` borders collapsed,
    /// the selected one `primary_bg` / `primary_fg`.
    pub fn tabs_ui(&mut self, ui: &mut Ui) {
        let labels = self.tab_labels();
        let selected = self.state.selected_tab();
        if let Some(tab) = segments(ui, &labels, selected) {
            self.set_tab(tab);
        }
    }

    /// The search field (`width` wide, 30 high) and the ‹ › history buttons,
    /// in a right-to-left ui: › first, then ‹, then the field.
    pub fn search_ui(&mut self, ui: &mut Ui, width: f32) {
        let s = metrics(ui).s;
        let (can_back, can_forward) = self.can_go();
        if history_button(ui, Icon::ChevronRight, can_forward, "Forward (Alt+Right)").clicked() {
            self.go_forward();
        }
        if history_button(ui, Icon::ChevronLeft, can_back, "Back to the previous page (Alt+Left)").clicked() {
            self.go_back();
        }
        ui.add_space(4.0 * s);
        let index = self.index.get_or_insert_with(RefIndex::build);
        let state = &mut self.state;
        let field = Field {
            text: &mut state.search,
            id_salt: Id::new("mips-reference-search"),
            width: Some(width),
            hint: SEARCH_HINT,
            state: FieldState::Normal,
            role: TypeRole::Body13,
        };
        let response = text_field_h(ui, field, SEARCH_H).on_hover_text(
            "Search mnemonics, names and descriptions (all words must match). Press Enter to open the best match.",
        );
        if state.focus_search {
            response.request_focus();
            state.focus_search = false;
        }
        state.search_focused = response.has_focus();
        state.refresh_scores(index);
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let best = state.rows(index).into_iter().find_map(|r| match r {
                NavRow::Entry { entry, .. } => Some(entry),
                NavRow::Section(_) => None,
            });
            if let Some(best) = best {
                let page = index.entries[best].page.clone();
                state.go(page, true);
            }
        }
    }

    /// The navigation list and the current page; consumes `nav.reference`.
    /// The page's `Open the example` pushes `Action::OpenExample`.
    pub fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if let Some(target) = cx.nav.reference.take() {
            self.open_target(&target);
        }
        let index = self.index.get_or_insert_with(RefIndex::build);
        let state = &mut self.state;
        state.refresh_scores(index);
        if !state.search_focused {
            let (back, forward) = ui.input_mut(|i| {
                (i.consume_key(Modifiers::ALT, Key::ArrowLeft), i.consume_key(Modifiers::ALT, Key::ArrowRight))
            });
            if back {
                state.go_back();
            }
            if forward {
                state.go_forward();
            }
        }
        // Show the page's tab when it was opened from elsewhere.
        if state.reveal == REVEAL_FRAMES
            && !state.searching()
            && let Some(at) = index.find(&state.page)
        {
            state.tab = RefTab::of(index.entries[at].group);
        }

        let p = palette(ui);
        let s = metrics(ui).s;
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let nav_w = metrics::text_w(ui, NAV_W, false).min(area.width() * 0.4).round();
        let nav_rect = Rect::from_min_max(area.min, pos2(area.left() + nav_w, area.bottom()));
        let page_rect = Rect::from_min_max(pos2(nav_rect.right() + 1.0, area.top()), area.max);
        ui.painter().vline(nav_rect.right() + 0.5, area.y_range(), Stroke::new(1.0, p.cell_border));

        let mut nav_ui = ui.new_child(UiBuilder::new().max_rect(nav_rect).layout(Layout::top_down(Align::Min)));
        nav_ui.set_clip_rect(nav_rect.intersect(ui.clip_rect()));
        if let Some(page) = nav_list(&mut nav_ui, state, index, &p) {
            state.go(page, false);
        }

        let mut page_ui = ui.new_child(UiBuilder::new().max_rect(page_rect).layout(Layout::top_down(Align::Min)));
        page_ui.set_clip_rect(page_rect.intersect(ui.clip_rect()));
        let page = state.page.clone();
        let can_back = !state.back.is_empty();
        let pad = vec2(PAGE_PAD[0], PAGE_PAD[1]) * s;
        let mut back_clicked = false;
        let mut scroll = egui::ScrollArea::vertical().id_salt(("reference_page", &page)).auto_shrink([false, false]);
        if let Some(y) = state.scroll_page.take() {
            scroll = scroll.vertical_scroll_offset(y);
        }
        let go = scroll
            .show(&mut page_ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(pad.x as i8, pad.y as i8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        back_clicked = crumb_row(ui, &breadcrumb(index, &page), can_back);
                        ui.add_space(12.0 * s);
                        // The detail pages lay their rows out 6 px apart.
                        ui.spacing_mut().item_spacing.y = 6.0 * s;
                        pages::show(ui, &page, index, cx.machine)
                    })
                    .inner
            })
            .inner;
        if back_clicked {
            state.go_back();
        }
        match go {
            Some(Go::Page(next)) => state.go(next, true),
            Some(Go::Example(i)) => cx.act(Action::OpenExample(i)),
            None => {}
        }
    }
}

/// The text of a segment (Sans 12.5).
fn seg_text(ui: &Ui, label: &str) -> GlyphText {
    let format = TextFormat {
        font_id: font_px(ui, false, Weight::Regular, 12.5),
        color: Color32::PLACEHOLDER,
        ..Default::default()
    };
    text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width())
}

/// Joined segments with 1 px `ink` borders; returns the tab clicked.
fn segments(ui: &mut Ui, labels: &[String], selected: Option<RefTab>) -> Option<RefTab> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(12.0, 4.0) * s;
    let texts: Vec<GlyphText> = labels.iter().map(|l| seg_text(ui, l)).collect();
    let height = texts.iter().map(|t| t.size().y).fold(0.0, f32::max) + 2.0 * pad.y;
    let widths: Vec<f32> = texts.iter().map(|t| t.size().x + 2.0 * pad.x).collect();
    let (rect, row) = ui.allocate_exact_size(vec2(widths.iter().sum(), height), Sense::hover());
    let mut clicked = None;
    let mut x = rect.left();
    let r = p.btn_radius;
    let last = labels.len().saturating_sub(1);
    for (i, (tab, (laid, w))) in RefTab::ALL.iter().zip(texts.iter().zip(&widths)).enumerate() {
        let seg = Rect::from_min_max(pos2(x, rect.top()), pos2(x + w, rect.bottom()));
        x += w;
        let response = ui.interact(seg, row.id.with(i), Sense::click());
        let on = selected == Some(*tab);
        let label = labels[i].clone();
        response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, on, &label));
        if ui.is_rect_visible(seg) {
            let look = seg_look(SegStyle::Ink, &p, on, response.hovered(), false);
            let corners = CornerRadius {
                nw: if i == 0 { r } else { 0 },
                sw: if i == 0 { r } else { 0 },
                ne: if i == last { r } else { 0 },
                se: if i == last { r } else { 0 },
            };
            ui.painter().rect_filled(seg, corners, look.bg);
            laid.paint(ui.painter(), seg.center() - laid.size() / 2.0, look.fg);
        }
        if response.clicked() {
            clicked = Some(*tab);
        }
        focus::ring_part(ui, &response, seg);
    }
    if ui.is_rect_visible(rect) {
        let ink = Stroke::new(1.0, p.ink);
        ui.painter().rect_stroke(rect, CornerRadius::same(r), ink, StrokeKind::Inside);
        let mut x = rect.left();
        for w in &widths[..last] {
            x += w;
            ui.painter().vline(x, rect.y_range(), ink);
        }
    }
    clicked
}

/// A ‹ or › button: a 24 px hit area with a painted 10 px chevron in `muted`
/// (`disabled` without history), `raised` on hover.
fn history_button(ui: &mut Ui, icon: Icon, enabled: bool, tip: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0) * s, sense);
    let name = if icon == Icon::ChevronLeft { "Back" } else { "Forward" };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    if ui.is_rect_visible(rect) {
        if enabled && (response.hovered() || response.has_focus()) {
            ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius.min(4)), p.raised);
        }
        let color = if enabled { p.muted } else { p.disabled };
        icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(10.0, 12.0) * s), icon, color);
        focus::ring(ui, &response);
    }
    if enabled { response.on_hover_text(tip) } else { response.on_hover_text(format!("{tip}: no page to go to")) }
}

/// The breadcrumb (Sans 12, `muted`) and, with history, a `‹ Back` link.
/// Returns whether the link was clicked.
fn crumb_row(ui: &mut Ui, crumb: &str, can_back: bool) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = font_px(ui, false, Weight::Regular, 12.0);
    let format = TextFormat { font_id: font.clone(), color: p.muted, ..Default::default() };
    let laid = text::layout_glyphs(ui.ctx(), &[(crumb, format)], TextWrapping::no_max_width());
    let back = can_back.then(|| {
        let format = TextFormat { font_id: font, color: p.accent, ..Default::default() };
        text::layout_glyphs(ui.ctx(), &[("\u{2039} Back", format)], TextWrapping::no_max_width())
    });
    let gap = 14.0 * s;
    let height = laid.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    laid.paint(ui.painter(), rect.min, p.muted);
    let Some(back) = back else { return false };
    let at = Rect::from_min_size(pos2(rect.left() + laid.size().x + gap, rect.top()), back.size());
    let response = ui.interact(at, ui.id().with("reference-crumb-back"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, "Back"));
    back.paint(ui.painter(), at.min, p.accent);
    if response.hovered() || response.has_focus() {
        ui.painter().hline(at.x_range(), at.bottom() - 1.0, Stroke::new(1.0, p.accent));
    }
    focus::ring(ui, &response);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Back to the previous page (Alt+Left)")
        .clicked()
}

/// The navigation list (padding 8 × 0, scrolls); returns a clicked page.
fn nav_list(ui: &mut Ui, state: &mut BrowserState, index: &RefIndex, p: &Palette) -> Option<Page> {
    let s = metrics(ui).s;
    let rows = state.rows(index);
    let selected = index.find(&state.page);
    let reveal = state.reveal > 0;
    if reveal {
        // Keep frames coming until the list has settled on the selected row.
        ui.ctx().request_repaint();
    }
    let mut clicked = None;
    egui::ScrollArea::vertical().id_salt("reference_nav_scroll").auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(8.0 * s);
        if state.searching() {
            let n = rows.len();
            let text = match n {
                0 => "No matches. Try fewer or shorter words.".to_string(),
                1 => "1 match".to_string(),
                n => format!("{n} matches"),
            };
            let color = if n == 0 { p.warn } else { p.muted };
            let font = font_px(ui, false, Weight::Regular, 12.0);
            let width = ui.available_width() - 28.0 * s;
            let laid = text::layout_glyphs(
                ui.ctx(),
                &[(&text, TextFormat { font_id: font, color, ..Default::default() })],
                TextWrapping::wrap_at_width(width.max(40.0)),
            );
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), laid.size().y + 8.0 * s), Sense::hover());
            laid.paint(ui.painter(), pos2(rect.left() + 14.0 * s, rect.top()), color);
        }
        let searching = state.searching();
        for row in &rows {
            match row {
                NavRow::Section(title) => section_row(ui, title, p),
                NavRow::Entry { entry, number } => {
                    let e = &index.entries[*entry];
                    let on = selected == Some(*entry);
                    let response = entry_row(ui, e, *number, on, searching, p);
                    if on && reveal {
                        response.scroll_to_me(Some(Align::Center));
                    }
                    if response.clicked() {
                        clicked = Some(e.page.clone());
                    }
                }
            }
        }
        ui.add_space(8.0 * s);
    });
    state.reveal = state.reveal.saturating_sub(1);
    clicked
}

/// A section title in the list: Sans 700 11, caps, +0.1 em, `muted`.
fn section_row(ui: &mut Ui, title: &str, p: &Palette) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let laid =
        text::glyph_text(ui, TypeRole::MenuGroup, title, p.muted, TextWrapping::truncate_at_width(width - 28.0 * s));
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 18.0 * s), Sense::hover());
    laid.paint(ui.painter(), pos2(rect.left() + 14.0 * s, rect.bottom() - laid.size().y - 6.0 * s), p.muted);
}

/// One row of the list (33 px, padding 0 × 14, gap 8): the number column
/// (Mono 11, `faint`, 22 px) and the title for topics; the mnemonic (Mono
/// 600) and a `muted` summary for the other entries. The selected row has
/// the `field` fill, a 4 px `accent` bar and a bold title.
fn entry_row(ui: &mut Ui, entry: &Entry, number: Option<usize>, selected: bool, kind: bool, p: &Palette) -> Response {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_H * s), Sense::click());
    let title = entry.title.trim();
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, title));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 0.0, p.field);
            let bar = Rect::from_min_size(rect.min, vec2(4.0 * s, rect.height()));
            painter.rect_filled(bar, 0.0, p.accent);
        } else if response.hovered() {
            painter.rect_filled(rect, 0.0, p.raised);
        }
        let mut x = rect.left() + 14.0 * s;
        let right = rect.right() - 14.0 * s;
        let center = rect.center().y;
        if let Some(n) = number {
            let font = font_px(ui, true, Weight::Regular, 11.0);
            // `faint` only on the panel: the selected row's number is `muted`.
            let color = if selected || response.hovered() { p.muted } else { p.faint };
            let laid = text::layout_glyphs(
                ui.ctx(),
                &[(&n.to_string(), TextFormat { font_id: font, color, ..Default::default() })],
                TextWrapping::no_max_width(),
            );
            laid.paint(painter, pos2(x, center - laid.size().y / 2.0), color);
            x += 22.0 * s + 8.0 * s;
        }
        // The right-hand kind while searching (`muted`, Mono 11).
        let mut text_right = right;
        if kind {
            let font = font_px(ui, true, Weight::Regular, 11.0);
            let laid = text::layout_glyphs(
                ui.ctx(),
                &[(&entry_kind(entry), TextFormat { font_id: font, color: p.muted, ..Default::default() })],
                TextWrapping::no_max_width(),
            );
            if laid.size().x < (right - x) * 0.4 {
                laid.paint(painter, pos2(right - laid.size().x, center - laid.size().y / 2.0), p.muted);
                text_right = right - laid.size().x - 8.0 * s;
            }
        }
        let weight = if selected { Weight::Bold } else { Weight::Regular };
        let mut runs: Vec<(&str, TextFormat)> = Vec::new();
        let title_font =
            if entry.code_title { font_px(ui, true, Weight::SemiBold, 13.0) } else { font_px(ui, false, weight, 13.0) };
        runs.push((title, TextFormat { font_id: title_font, color: p.ink, ..Default::default() }));
        let summary;
        if entry.code_title && !entry.summary.is_empty() {
            summary = format!("  {}", entry.summary);
            let font = font_px(ui, false, Weight::Regular, 12.0);
            runs.push((&summary, TextFormat { font_id: font, color: p.muted, ..Default::default() }));
        }
        let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::truncate_at_width((text_right - x).max(10.0)));
        laid.paint(painter, pos2(x, center - laid.size().y / 2.0), p.ink);
        focus::ring(ui, &response);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if entry.summary.is_empty() { response } else { response.on_hover_text(&entry.summary) }
}
