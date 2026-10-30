//! Built-in MIPS reference browser with search.
//!
//! Two panes: on the left a search box and collapsible groups (topics,
//! instructions by category, pseudo-instructions, directives, syscalls,
//! registers, exceptions); on the right the selected page. Other panels open
//! pages by setting `nav.reference` (see [`RefTarget`]), which this panel
//! consumes. Back/Forward retrace the pages visited.

pub mod dock;
pub mod highlight;
pub mod index;
pub mod isa_info;
pub mod markdown;
pub mod pages;
#[cfg(test)]
pub mod test_support;
pub mod widgets;

pub use dock::ReferenceDock;

use super::{PanelCtx, RefTarget};
use crate::theme::{Palette, palette};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Align, RichText, Sense, TextStyle, Ui};
use index::{Entry, Group, Page, RefIndex, Resolved};

/// Pages remembered for Back.
const HISTORY_LIMIT: usize = 100;

/// Frames during which the navigation list keeps scrolling to the selected
/// entry (long enough for a collapsing header to finish opening).
const REVEAL_FRAMES: u8 = 12;

/// The reference browser: navigation pane, search and pages.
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
    /// Frames left in which to scroll the navigation list to the current
    /// page and keep its group open.
    reveal: u8,
    focus_search: bool,
}

impl BrowserState {
    /// Open `page`, remembering the current one for Back.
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
        } else if self.scores_for.as_deref() != Some(query.as_str()) {
            self.scores = index.search(&query);
            self.scores_for = Some(query);
        }
    }

    fn searching(&self) -> bool {
        self.scores_for.is_some()
    }

    fn matches(&self, i: usize) -> bool {
        !self.searching() || self.scores.get(i).copied().flatten().is_some()
    }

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
}

impl Default for ReferenceBrowser {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceBrowser {
    /// A browser on the home page (the index is built on first draw).
    pub fn new() -> Self {
        Self { index: None, state: BrowserState::default() }
    }

    /// Draw the toolbar, navigation pane and current page; consumes `nav.reference`.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let index = self.index.get_or_insert_with(RefIndex::build);
        let state = &mut self.state;
        if let Some(target) = cx.nav.reference.take() {
            state.open_target(index, &target);
        }
        let pal = palette(ui);

        toolbar(ui, state, index, &pal);

        // A third of the tab by default (the user can drag the divider).
        let nav_width = (ui.available_width() * 0.35).clamp(150.0, 260.0);
        egui::Panel::left(ui.id().with("reference_nav"))
            .resizable(true)
            .default_size(nav_width)
            .min_size(120.0)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 0, right: 6, top: 0, bottom: 0 }))
            .show(ui, |ui| nav_pane(ui, state, index, &pal));

        let page_frame = egui::Frame::NONE.inner_margin(egui::Margin { left: 10, right: 2, top: 0, bottom: 0 });
        egui::CentralPanel::default().frame(page_frame).show(ui, |ui| {
            let page = state.page.clone();
            let clicked = egui::ScrollArea::vertical()
                .id_salt(("reference_page", &page))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.add_space(2.0);
                    let go = pages::show(ui, &page, index, cx.machine);
                    ui.add_space(12.0);
                    go
                })
                .inner;
            if let Some(next) = clicked {
                state.go(next, true);
            }
        });
    }
}

/// Back / Forward / Home and the breadcrumb of the current page.
fn toolbar(ui: &mut Ui, state: &mut BrowserState, index: &RefIndex, pal: &Palette) {
    ui.horizontal(|ui| {
        if ui
            .add_enabled(!state.back.is_empty(), egui::Button::new("⬅").small())
            .on_hover_text("Back to the previous page")
            .clicked()
        {
            state.go_back();
        }
        if ui.add_enabled(!state.forward.is_empty(), egui::Button::new("➡").small()).on_hover_text("Forward").clicked()
        {
            state.go_forward();
        }
        if ui.small_button("🏠 Home").on_hover_text("The reference start page").clicked() {
            state.go(Page::Home, false);
        }
        ui.separator();
        let crumb = match index.find(&state.page) {
            Some(i) => {
                let e = &index.entries[i];
                let mut parts = vec![e.group.title().to_string()];
                if !e.sub.is_empty() {
                    parts.push(e.sub.to_string());
                }
                parts.push(e.title.trim().to_string());
                parts.join("  ›  ")
            }
            None if state.page == Page::Home => "Home".to_string(),
            None => "Reference".to_string(),
        };
        ui.label(RichText::new(crumb).color(pal.muted));
    });
    ui.separator();
}

/// Search box and the grouped list of entries.
fn nav_pane(ui: &mut Ui, state: &mut BrowserState, index: &RefIndex, pal: &Palette) {
    ui.horizontal(|ui| {
        let clear_w = if state.search.is_empty() { 0.0 } else { 28.0 };
        let resp = ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .id(ui.make_persistent_id("reference_search"))
                .hint_text("🔍 Search: add, print, $sp…")
                .desired_width((ui.available_width() - clear_w).max(60.0)),
        );
        let resp = resp.on_hover_text(
            "Search mnemonics, names and descriptions (all words must match). Press Enter to open the best match.",
        );
        if state.focus_search {
            resp.request_focus();
            state.focus_search = false;
        }
        state.refresh_scores(index);
        if resp.lost_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
            && let Some(best) = index.best_match(&state.search)
        {
            let page = index.entries[best].page.clone();
            state.go(page, true);
        }
        if !state.search.is_empty() && ui.small_button("✖").on_hover_text("Clear the search").clicked() {
            state.search.clear();
            state.refresh_scores(index);
            state.reveal = REVEAL_FRAMES;
        }
    });
    if state.searching() {
        let n = state.match_count();
        let text = match n {
            0 => "No matches. Try fewer or shorter words.".to_string(),
            1 => "1 match".to_string(),
            n => format!("{n} matches"),
        };
        ui.label(RichText::new(text).small().color(if n == 0 { pal.warning } else { pal.muted }));
    }
    ui.add_space(2.0);

    let selected = index.find(&state.page);
    let reveal = state.reveal > 0;
    if reveal {
        // Keep frames coming until the list has settled on the selected row.
        ui.ctx().request_repaint();
    }
    let mut clicked: Option<Page> = None;
    egui::ScrollArea::vertical().id_salt("reference_nav_scroll").auto_shrink([false, false]).show(ui, |ui| {
        let searching = state.searching();
        for group in Group::ALL {
            let members: Vec<usize> =
                (0..index.entries.len()).filter(|&i| index.entries[i].group == group && state.matches(i)).collect();
            if searching && members.is_empty() {
                continue;
            }
            let contains_selected = selected.is_some_and(|s| members.contains(&s));
            let title =
                if searching { format!("{} ({})", group.title(), members.len()) } else { group.title().to_string() };
            let mut header = egui::CollapsingHeader::new(RichText::new(title).strong())
                .id_salt(("ref-group", group, searching))
                .default_open(searching || group == Group::Topics);
            if reveal && contains_selected {
                header = header.open(Some(true));
            }
            header
                .show(ui, |ui| {
                    if members.is_empty() {
                        ui.label(RichText::new("(nothing documented yet)").weak().small());
                        return;
                    }
                    // Sub-groups (instruction categories, register files) in order of appearance.
                    let mut subs: Vec<&'static str> = Vec::new();
                    for &i in &members {
                        let sub = index.entries[i].sub;
                        if !subs.contains(&sub) {
                            subs.push(sub);
                        }
                    }
                    for sub in subs {
                        let rows: Vec<usize> =
                            members.iter().copied().filter(|&i| index.entries[i].sub == sub).collect();
                        if sub.is_empty() {
                            entry_rows(ui, index, &rows, selected, reveal, &mut clicked);
                            continue;
                        }
                        let title = if searching { format!("{sub} ({})", rows.len()) } else { sub.to_string() };
                        let mut sub_header = egui::CollapsingHeader::new(title)
                            .id_salt(("ref-sub", group, sub, searching))
                            .default_open(searching);
                        if reveal && selected.is_some_and(|s| rows.contains(&s)) {
                            sub_header = sub_header.open(Some(true));
                        }
                        sub_header.show(ui, |ui| entry_rows(ui, index, &rows, selected, reveal, &mut clicked));
                    }
                })
                .header_response
                .on_hover_text(group.tooltip());
        }
    });
    state.reveal = state.reveal.saturating_sub(1);
    if let Some(page) = clicked {
        state.go(page, false);
    }
}

fn entry_rows(
    ui: &mut Ui,
    index: &RefIndex,
    rows: &[usize],
    selected: Option<usize>,
    reveal: bool,
    clicked: &mut Option<Page>,
) {
    for &i in rows {
        let entry = &index.entries[i];
        let is_selected = selected == Some(i);
        let resp = entry_row(ui, entry, is_selected);
        if is_selected && reveal {
            resp.scroll_to_me(Some(Align::Center));
        }
        if resp.clicked() {
            *clicked = Some(entry.page.clone());
        }
    }
}

/// One full-width, selectable row: title (monospace for code) and a dimmed,
/// truncated summary.
fn entry_row(ui: &mut Ui, entry: &Entry, selected: bool) -> egui::Response {
    let height = ui.spacing().interact_size.y.max(ui.text_style_height(&TextStyle::Monospace) + 2.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact_selectable(&resp, selected);
        if selected || resp.hovered() {
            ui.painter().rect(
                rect,
                visuals.corner_radius,
                visuals.weak_bg_fill,
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            );
        }
        let title_font = if entry.code_title {
            TextStyle::Monospace.resolve(ui.style())
        } else {
            TextStyle::Body.resolve(ui.style())
        };
        let mut job =
            LayoutJob { wrap: TextWrapping::truncate_at_width((rect.width() - 8.0).max(10.0)), ..Default::default() };
        let title_color = if selected { visuals.text_color() } else { ui.visuals().text_color() };
        job.append(entry.title.trim_start(), 0.0, TextFormat::simple(title_font, title_color));
        if !entry.summary.is_empty() {
            let small = TextStyle::Small.resolve(ui.style());
            job.append(&entry.summary, 8.0, TextFormat::simple(small, ui.visuals().weak_text_color()));
        }
        let galley = ui.painter().layout_job(job);
        let pos = egui::pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(pos, galley, title_color);
    }
    if entry.summary.is_empty() { resp } else { resp.on_hover_text(&entry.summary) }
}

#[cfg(test)]
mod tests {
    use super::test_support::{Harness, key, text};
    use super::*;
    use mips_core::isa::Op;
    use mips_core::{IoRequest, Status};

    fn draw(p: &mut ReferenceBrowser) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| p.ui(ui, cx)
    }

    #[test]
    fn every_page_renders() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        h.frames(1, draw(&mut p));
        let mut pages: Vec<Page> = p.index.as_ref().unwrap().entries.iter().map(|e| e.page.clone()).collect();
        // Plus pages that have no list entry.
        pages.extend([Page::Home, Page::Syscall(999), Page::Register(usize::MAX), Page::Topic(usize::MAX)]);
        // With and without a loaded program (register pages show live values).
        for status in [Status::Idle, Status::WaitingForInput(IoRequest::ReadInt)] {
            h.machine.status = status;
            for page in &pages {
                p.state.go(page.clone(), true);
                h.frames(1, draw(&mut p));
            }
        }
        // Narrow panes too.
        h.screen = egui::vec2(260.0, 300.0);
        for op in [Op::Add, Op::Ext, Op::Bc1t, Op::CEqD, Op::Syscall] {
            p.state.go(Page::Instruction(op), true);
            h.frames(2, draw(&mut p));
        }
    }

    #[test]
    fn navigation_requests_are_consumed() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        h.nav.reference = Some(RefTarget::Instruction(Op::Lw));
        h.frames(1, draw(&mut p));
        assert!(h.nav.reference.is_none());
        assert_eq!(p.state.page, Page::Instruction(Op::Lw));
        h.nav.reference = Some(RefTarget::Register("$sp".into()));
        h.frames(1, draw(&mut p));
        assert!(matches!(p.state.page, Page::Register(_)));
        h.nav.reference = Some(RefTarget::Search("sltiu".into()));
        h.frames(1, draw(&mut p));
        assert_eq!(p.state.search, "sltiu");
        assert_eq!(p.state.page, Page::Instruction(Op::Sltiu));
        for target in [
            RefTarget::Pseudo("li".into()),
            RefTarget::Directive(".word".into()),
            RefTarget::Syscall(4),
            RefTarget::Topic("getting-started".into()),
        ] {
            h.nav.reference = Some(target);
            h.frames(1, draw(&mut p));
            assert!(h.nav.reference.is_none());
        }
        // Back retraces the visited pages.
        let visited = p.state.back.len();
        assert!(visited >= 4);
        p.state.go_back();
        p.state.go_forward();
        assert_eq!(p.state.back.len(), visited);
    }

    #[test]
    fn a_search_request_for_a_loose_word_lists_matches_without_jumping() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        h.nav.reference = Some(RefTarget::Instruction(Op::Lw));
        h.frames(1, draw(&mut p));
        // "main" only occurs in descriptions (the div page mentions "remainder").
        h.nav.reference = Some(RefTarget::Search("main".into()));
        h.frames(2, draw(&mut p));
        assert_eq!(p.state.page, Page::Instruction(Op::Lw), "the page stays");
        assert_eq!(p.state.search, "main");
        assert!(p.state.match_count() > 0);
        assert!(h.painted().contains("matches"), "{}", h.painted());
    }

    #[test]
    fn typing_a_search_and_pressing_enter_opens_the_best_match() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        h.frames(1, draw(&mut p));
        // Focus the search box through the panel's own request.
        p.state.focus_search = true;
        h.frames(1, draw(&mut p));
        h.frame(vec![text("BGEZAL")], draw(&mut p));
        assert!(p.state.searching());
        assert!(p.state.match_count() >= 1);
        h.frame(vec![key(egui::Key::Enter)], draw(&mut p));
        assert_eq!(p.state.page, Page::Instruction(Op::Bgezal));
        // A search with no results says so instead of showing an empty list.
        p.state.search = "qqqqzzzz".into();
        h.frames(1, draw(&mut p));
        assert_eq!(p.state.match_count(), 0);
    }

    /// Draw `page` in a tall window and return the painted text.
    fn page_text(h: &mut Harness, p: &mut ReferenceBrowser, page: Page) -> String {
        h.screen = egui::vec2(1000.0, 4000.0);
        p.state.go(page, false);
        h.frames(2, draw(p));
        h.painted()
    }

    #[test]
    fn pages_show_the_real_docs() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        // Instruction pages link to the notation explainer.
        let notation = mips_core::docs::topic("reference-notation").expect("topic exists");
        let text = page_text(&mut h, &mut p, Page::Instruction(Op::Add));
        assert!(text.contains(notation.title), "{text}");
        // Exception pages use docs::exception_docs (description and advice).
        let ov = mips_core::docs::exception_doc(mips_core::ExceptionCause::Overflow);
        let text = page_text(&mut h, &mut p, Page::Exception(12));
        assert!(text.contains("Tracking it down"), "{text}");
        let first_words: String = ov.advice.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        assert!(text.contains(&first_words), "{first_words:?} in {text}");
        // Pseudo pages show every documented form (blt has a register and an immediate form).
        let text = page_text(&mut h, &mut p, Page::Pseudo("blt".into()));
        assert!(text.contains("Form 2:"), "{text}");
    }

    #[test]
    fn register_targets_resolve_with_or_without_dollar() {
        let mut h = Harness::new();
        let mut p = ReferenceBrowser::new();
        for (target, expected) in [
            ("pc", "pc"),
            ("$hi", "hi"),
            ("lo", "lo"),
            ("$f12", "$f12"),
            ("f12", "$f12"),
            ("$12 (Status)", "$12 (Status)"),
        ] {
            h.nav.reference = Some(RefTarget::Register(target.into()));
            h.frames(1, draw(&mut p));
            let Page::Register(i) = p.state.page else { panic!("{target}: {:?}", p.state.page) };
            assert_eq!(p.index.as_ref().unwrap().registers[i].name, expected, "{target}");
        }
    }

    #[test]
    fn history_is_bounded() {
        let mut s = BrowserState::default();
        for op in Op::all().take(HISTORY_LIMIT + 20) {
            s.go(Page::Instruction(op), false);
        }
        assert_eq!(s.back.len(), HISTORY_LIMIT);
        // Re-opening the current page does not grow the history.
        let page = s.page.clone();
        s.go(page, true);
        assert_eq!(s.back.len(), HISTORY_LIMIT);
        assert_eq!(s.reveal, REVEAL_FRAMES);
    }
}
