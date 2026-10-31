//! Write dock Examples tab: the bundled example programs (WA §4.4).
//!
//! Grouped by category in `EXAMPLES` order. A row shows the title, the first
//! clause of the description and the example's tag; a click opens it
//! through the unsaved-changes prompt (`Action::OpenExample`, PLAN D17).

use super::{Action, PanelCtx, TabBadge};
use crate::examples::{EXAMPLES, Example, tags};
use crate::theme::palette;
use crate::wb::text::{self, Weight};
use crate::wb::{self, Tone, TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, CursorIcon, Margin, ScrollArea, Sense, TextWrapMode, Ui, pos2, vec2};

/// The line above the list (verbatim, PLAN D17: one document, so an example
/// replaces it after the unsaved prompt).
pub const TOP_LINE: &str = "Opens a copy of the example \u{2014} you\u{2019}ll be asked to save your changes first.";

/// The first clause of a description, lower-cased like running text:
/// cut at `; `, `: `, `. ` or ` (`, or at the first `, ` after three or more
/// words ("Read a name (syscall 8) and …" → "read a name").
pub fn first_clause(description: &str) -> String {
    let text = description.trim().trim_end_matches('.');
    let mut end = text.len();
    for pat in ["; ", ": ", ". ", " ("] {
        if let Some(i) = text.find(pat) {
            end = end.min(i);
        }
    }
    let mut from = 0;
    while let Some(i) = text[from..end].find(", ") {
        let at = from + i;
        if text[..at].split_whitespace().count() >= 3 {
            end = at;
            break;
        }
        from = at + 2;
    }
    let clause = &text[..end];
    // "Print a string" → "print a string"; "CP0 …", "I/O …" keep their case.
    let first_word = clause.split_whitespace().next().unwrap_or("");
    let mut chars = first_word.chars();
    let capitalised = chars.next().is_some_and(char::is_uppercase) && chars.all(|c| !c.is_uppercase());
    if capitalised {
        let mut c = clause.chars();
        c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
    } else {
        clause.to_string()
    }
}

/// The categories in `EXAMPLES` order, each with its examples (index, example).
pub fn groups() -> Vec<(&'static str, Vec<(usize, &'static Example)>)> {
    let mut groups: Vec<(&'static str, Vec<(usize, &'static Example)>)> = Vec::new();
    for (i, e) in EXAMPLES.iter().enumerate() {
        match groups.last_mut() {
            Some((cat, list)) if *cat == e.category => list.push((i, e)),
            _ => groups.push((e.category, vec![(i, e)])),
        }
    }
    groups
}

/// The Examples tab of the Write dock.
#[derive(Debug, Default)]
pub struct ExampleListPanel;

impl ExampleListPanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0 * s);
            ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
            text::label_with_glyphs(ui, TypeRole::Body, TOP_LINE, p.muted);
            ScrollArea::vertical().id_salt("example-list").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for (n, (category, list)) in groups().into_iter().enumerate() {
                    if n > 0 {
                        ui.add_space(10.0 * s);
                    }
                    ui.add_space(4.0 * s);
                    wb::eyebrow(ui, category, Tone::Label);
                    ui.add_space(4.0 * s);
                    for (i, example) in list {
                        if example_row(ui, example).clicked() {
                            cx.act(Action::OpenExample(i));
                        }
                    }
                }
            });
        });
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

/// One row: grid 1fr | 84, padding 6 × 0, a dashed top rule; the title
/// (13 bold) and the first clause (12 `muted`) on the left, the tag (11
/// `muted`) on the right.
fn example_row(ui: &mut Ui, example: &Example) -> egui::Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let h = 12.0 * s + text::row_height(ui, TypeRole::Body13);
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, 0.0, p.raised);
        }
        wb::table::dashed_rule(painter, rect.top() + 1.0, rect.x_range(), p.dashed);
        let tag_w = wb::metrics::text_w(ui, 84.0, false);
        let tag = text::glyph_text(ui, TypeRole::Micro, tags(example), p.muted, TextWrapping::no_max_width());
        let mid = rect.center().y;
        tag.paint(painter, pos2(rect.right() - tag.size().x, mid - tag.size().y / 2.0), p.muted);
        let title_font = text::font_weighted(ui, TypeRole::Body13, Weight::Bold);
        let clause = format!(" {}", first_clause(example.description));
        let runs = [
            // Without Body13's line height, so the runs share a baseline.
            (example.title, text::format_with(title_font, TypeRole::Ui, p.ink)),
            (clause.as_str(), text::format(ui, TypeRole::Ui, p.muted)),
        ];
        let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::truncate_at_width((width - tag_w).max(10.0)));
        laid.paint(painter, pos2(rect.left(), mid - laid.size().y / 2.0), p.ink);
    }
    wb::focus::ring(ui, &response);
    response.on_hover_text(example.description).on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_clauses_read_like_the_boards() {
        assert_eq!(
            first_clause("Print a string with syscall 4 and exit with syscall 10."),
            "print a string with syscall 4 and exit with syscall 10"
        );
        assert_eq!(
            first_clause("Read a name (syscall 8) and an age (syscall 5) from the console and answer."),
            "read a name"
        );
        assert_eq!(
            first_clause("add, sub, mul and div with HI/LO, 64-bit products, and signed vs unsigned printing."),
            "add, sub, mul and div with HI/LO"
        );
        assert_eq!(
            first_clause("Recursion with one stack frame per call; watch $sp and the stack view."),
            "recursion with one stack frame per call"
        );
        assert_eq!(first_clause("Masks, shifts, rotates, bit fields and bit tricks."), "masks, shifts, rotates");
        assert_eq!(first_clause("CP0 registers: Status and Cause."), "CP0 registers");
        assert_eq!(first_clause("I/O with files."), "I/O with files");
        for e in EXAMPLES {
            let clause = first_clause(e.description);
            assert!(!clause.is_empty() && clause.len() <= e.description.len(), "{}", e.file_name);
        }
    }

    #[test]
    fn groups_follow_the_menu_order() {
        let groups = groups();
        let cats: Vec<&str> = groups.iter().map(|(c, _)| *c).collect();
        assert_eq!(
            cats,
            ["Basics", "Arrays and strings", "Functions", "Floating point", "System calls", "Devices", "Advanced"]
        );
        let indices: Vec<usize> = groups.iter().flat_map(|(_, l)| l.iter().map(|(i, _)| *i)).collect();
        assert_eq!(indices, (0..EXAMPLES.len()).collect::<Vec<_>>());
    }
}
