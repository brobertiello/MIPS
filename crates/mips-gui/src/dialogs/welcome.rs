//! The Welcome window (WN §6, board `5-windows/WinWelcome.png`) and the
//! session-restore toast builders (WN §4.4, SS §9.5).
//!
//! A modal 640 px wide on the scrim, as tall as its content, at the order of
//! [`help::MODAL_ORDER`] (above the toasts): the MIPS/LAB logo and a
//! line that says what is loaded, three step cards (1 · WRITE, 2 · ASSEMBLE,
//! 3 · RUN; the first adapts to the loaded example or file, D50), three tips,
//! and a footer with "Show at startup", "Open an example…" and the primary
//! "Start with {file}". Esc closes it; a backdrop click does not.

use super::help::{self, LogoLine};
use crate::examples::EXAMPLES;
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind, RESTORE_SECONDS, Ttl};
use crate::panels::Action;
use crate::theme::palette;
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::icons::{self, Icon};
use crate::wb::metrics::metrics;
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, GlyphText, TypeRole, Weight};
use crate::wb::window::Scrim;
use crate::workbench::Stage;
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Align, Id, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};

/// What the user picked in the welcome window. Welcome emits `OpenExamples`
/// and `Start`; `GettingStarted`, `OpenExample` and `Reference` are legacy
/// choices that `app/windows.rs` still handles (INTEGRATION removes them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeChoice {
    /// Show the Examples tab.
    OpenExamples,
    /// Close and start with the loaded program.
    Start,
    GettingStarted,
    OpenExample(usize),
    Reference,
}

/// One step card of the welcome window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// "1 · WRITE" (mono 600, label colour).
    pub label: &'static str,
    /// "Read the code" (bold).
    pub title: &'static str,
    /// The muted description. The first card's begins with what is loaded
    /// ([`write_step_text`]).
    pub text: &'static str,
}

/// The three steps, in order.
pub const WELCOME_STEPS: [Step; 3] = [
    Step { label: "1 · WRITE", title: "Read the code", text: "Hover any instruction for help." },
    Step {
        label: "2 · ASSEMBLE",
        title: "Press F3",
        text: "See each line become machine code and where it lands in memory.",
    },
    Step {
        label: "3 · RUN",
        title: "Step with F7",
        text: "Watch registers, the stack and the datapath change. F8 steps back.",
    },
];

/// The three tips under the steps (bullet › in `accent`).
pub const WELCOME_TIPS: [&str; 3] = [
    "Click the gutter next to a line number to add a breakpoint.",
    "Press F1 on any instruction, register or directive to open its reference.",
    "Settings ▸ Machine turns on branch delay slots when your course needs them.",
];

/// The checkbox's label.
pub const SHOW_AT_STARTUP: &str = "Show at startup";
/// The secondary button.
pub const OPEN_EXAMPLE_LABEL: &str = "Open an example…";
/// Width of the window (board px).
pub const WELCOME_W: f32 = 640.0;

/// Hover text of the welcome window's "show on startup" checkbox, naming the
/// Help menu item exactly.
pub fn reopen_hint() -> String {
    format!("You can reopen it any time from Help › {}.", crate::menus::WELCOME_TIPS_LABEL)
}

/// The line beside the logo: a sample program, or the user's own file.
pub fn welcome_heading(file_label: &str, example: Option<&str>) -> String {
    match example {
        Some(_) => "Welcome — a sample program is already loaded".to_string(),
        None => format!("Welcome back — {file_label} is open"),
    }
}

/// The first card's text: the example's description, or that the file is
/// open (WN §6, D50).
pub fn write_step_text(file_label: &str, example: Option<&str>) -> String {
    let hover = WELCOME_STEPS[0].text;
    match example.and_then(|name| EXAMPLES.iter().find(|e| e.file_name == name)) {
        Some(e) => format!("{file_label}: {} {hover}", e.description),
        None => format!("{file_label} is open in the editor. {hover}"),
    }
}

/// The primary button's label.
pub fn start_label(file_label: &str) -> String {
    format!("Start with {file_label}")
}

/// Where the parts of the window were last drawn (tests click them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WelcomeRects {
    pub window: Rect,
    pub checkbox: Rect,
    pub examples: Rect,
    pub start: Rect,
}

impl Default for WelcomeRects {
    fn default() -> Self {
        Self { window: Rect::NOTHING, checkbox: Rect::NOTHING, examples: Rect::NOTHING, start: Rect::NOTHING }
    }
}

/// The id of the Welcome modal.
pub fn welcome_id() -> Id {
    Id::new("mips-welcome")
}

/// The rects of the last frame's Welcome window, if it was drawn.
pub fn welcome_rects(ctx: &egui::Context) -> Option<WelcomeRects> {
    ctx.data(|d| d.get_temp::<WelcomeRects>(welcome_id().with("rects")))
}

/// The welcome window (while `open`); returns the user's choice. Esc closes
/// it without a choice.
pub fn welcome_window(ctx: &egui::Context, open: &mut bool, wcx: &mut super::WindowCtx) -> Option<WelcomeChoice> {
    if !*open {
        return None;
    }
    let file_label = wcx.file_label;
    let example = wcx.example;
    let show_on_startup = &mut wcx.settings.show_welcome;
    let mut rects = WelcomeRects::default();
    let shown = help::modal_above_toasts(ctx, welcome_id(), WELCOME_W, Scrim::Normal, |ui| {
        let top = ui.cursor().top();
        header(ui, &welcome_heading(file_label, example));
        steps(ui, &write_step_text(file_label, example));
        tips(ui);
        let choice = footer(ui, show_on_startup, &start_label(file_label), &mut rects);
        rects.window = Rect::from_min_max(pos2(ui.min_rect().left(), top), ui.min_rect().max);
        choice
    });
    ctx.data_mut(|d| d.insert_temp(welcome_id().with("rects"), rects));
    let choice = shown.inner;
    if choice.is_some() || shown.esc {
        *open = false;
    }
    // Start closes the window and shows Write (WN §6), also when Welcome was
    // reopened from Help in another stage; Open an example… shows the
    // Examples tab, which is in Write.
    if choice == Some(WelcomeChoice::Start) && wcx.stage != Stage::Write {
        wcx.actions.push(Action::SwitchStage(Stage::Write));
    }
    choice
}

/// Header (padding 18 22 10): the logo and the heading on one baseline.
fn header(ui: &mut Ui, heading: &str) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let pad = (22.0 * s, 18.0 * s, 10.0 * s);
    let line = LogoLine::new(ui, heading, 14.0, 10.0, width - 2.0 * pad.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, pad.1 + line.size().y + pad.2), Sense::hover());
    line.paint(ui, pos2(rect.left() + pad.0, rect.top() + pad.1));
}

/// The three step cards (gap 10, padding 0 22 14), all as tall as the tallest.
fn steps(ui: &mut Ui, write_text: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (pad_x, pad_b, gap, inner) = (22.0 * s, 14.0 * s, 10.0 * s, 10.0 * s);
    let card_w = ((width - 2.0 * pad_x - 2.0 * gap) / 3.0).max(40.0);
    let wrap = TextWrapping::wrap_at_width((card_w - 2.0 * inner - 2.0).max(10.0));
    let label_font = text::font_weighted(ui, TypeRole::Key, Weight::SemiBold);
    let title_font = help::px_font(ui, TypeRole::CardTitle, 13.5);
    let mut text_format = text::format_with(help::px_font(ui, TypeRole::Ui, 12.0), TypeRole::Ui, p.muted);
    text_format.line_height = Some(17.0 * text_format.font_id.size / 12.0);
    let cards: Vec<[GlyphText; 3]> = WELCOME_STEPS
        .iter()
        .enumerate()
        .map(|(i, step)| {
            let body = if i == 0 { write_text } else { step.text };
            [
                text::layout_glyphs(
                    ui.ctx(),
                    &[(step.label, text::format_with(label_font.clone(), TypeRole::Key, p.label))],
                    wrap.clone(),
                ),
                text::layout_glyphs(
                    ui.ctx(),
                    &[(step.title, text::format_with(title_font.clone(), TypeRole::CardTitle, p.ink))],
                    wrap.clone(),
                ),
                text::layout_glyphs(ui.ctx(), &[(body, text_format.clone())], wrap.clone()),
            ]
        })
        .collect();
    let content_h = |c: &[GlyphText; 3]| c.iter().map(|t| t.size().y).sum::<f32>() + 2.0 * 4.0 * s;
    let card_h = cards.iter().map(content_h).fold(0.0, f32::max) + 2.0 * inner + 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, card_h + pad_b), Sense::hover());
    for (i, card) in cards.iter().enumerate() {
        let x = rect.left() + pad_x + i as f32 * (card_w + gap);
        let frame = Rect::from_min_size(pos2(x, rect.top()), vec2(card_w, card_h));
        ui.painter().rect_stroke(frame, 0.0, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let mut y = frame.top() + inner + 1.0;
        let colors = [p.label, p.ink, p.muted];
        for (laid, color) in card.iter().zip(colors) {
            laid.paint(ui.painter(), pos2(frame.left() + inner + 1.0, y), color);
            y += laid.size().y + 4.0 * s;
        }
    }
}

/// The tips (13 px, 6 px apart, padding 0 22 14), each after an accent ›.
fn tips(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (pad_x, pad_b, gap) = (22.0 * s, 14.0 * s, 6.0 * s);
    let bullet = text::glyph_text(ui, TypeRole::Body13, "›", p.accent, TextWrapping::no_max_width());
    let indent = bullet.size().x + 8.0 * s;
    let wrap = TextWrapping::wrap_at_width((width - 2.0 * pad_x - indent).max(10.0));
    let laid: Vec<GlyphText> =
        WELCOME_TIPS.iter().map(|t| text::glyph_text(ui, TypeRole::Body13, t, p.ink, wrap.clone())).collect();
    let total = laid.iter().map(|t| t.size().y).sum::<f32>() + gap * (laid.len().saturating_sub(1)) as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(width, total + pad_b), Sense::hover());
    let mut y = rect.top();
    for tip in &laid {
        bullet.paint(ui.painter(), pos2(rect.left() + pad_x, y), p.accent);
        tip.paint(ui.painter(), pos2(rect.left() + pad_x + indent, y), p.ink);
        y += tip.size().y + gap;
    }
}

/// The footer (padding 12 × 22, dashed top rule): Show at startup left,
/// Open an example… and the primary Start with {file} right.
fn footer(ui: &mut Ui, show: &mut bool, start: &str, rects: &mut WelcomeRects) -> Option<WelcomeChoice> {
    let p = palette(ui);
    let m = metrics(ui);
    let pad = vec2(22.0, 12.0) * m.s;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, m.footer_button_h + 2.0 * pad.y), Sense::hover());
    dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
    let row = rect.shrink2(pad);
    let mut choice = None;
    let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 8.0 * m.s;
    let start_button = WbButton::new(start).kind(ButtonKind::Accent).size(ButtonSize::Footer).show(&mut right);
    rects.start = start_button.rect;
    if start_button.clicked() {
        choice = Some(WelcomeChoice::Start);
    }
    let examples = WbButton::new(OPEN_EXAMPLE_LABEL)
        .kind(ButtonKind::Secondary)
        .size(ButtonSize::Footer)
        .tooltip("Pick a ready-made program in the Examples tab")
        .show(&mut right);
    rects.examples = examples.rect;
    if examples.clicked() {
        choice = Some(WelcomeChoice::OpenExamples);
    }
    let mut left = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
    let checkbox = help::muted_checkbox(&mut left, show, SHOW_AT_STARTUP).on_hover_text(reopen_hint());
    rects.checkbox = checkbox.rect;
    choice
}

/// The session-restore card for a restored draft (WN §4.4): Info with a
/// painted ↺, the name in bold, a Dismiss action, 10 s. Without a time of day
/// the "from {hh:mm}" part is left out.
pub fn restored_draft_notice(name: &str, time: Option<String>) -> NoticeBuilder {
    let lead = "Restored your unsaved draft of ";
    let when = time.map(|t| format!(" from {t}")).unwrap_or_default();
    let detail = format!("{lead}{name}{when} (the ● means it isn’t saved yet).");
    NoticeBuilder::new(NoticeKind::Info, "")
        .detail(detail)
        .bold(lead.len()..lead.len() + name.len())
        .icon(icons::glyph_icon('↺').unwrap_or(Icon::Undo))
        .action(NoticeAction::Dismiss)
        .ttl(Ttl::Secs(RESTORE_SECONDS))
        .toast()
}

/// The session-restore card for a file that could not be reopened (WN §4.4):
/// a Warning with the path in bold. `err` = None: the file is gone and was
/// removed from Recent; otherwise the reason.
pub fn reopen_failed_notice(path: &str, err: Option<&str>) -> NoticeBuilder {
    let lead = "Couldn’t reopen ";
    let detail = match err {
        None => format!("{lead}{path} — it was removed from Recent."),
        Some(err) => format!("{lead}{path}: {}.", err.trim().trim_end_matches('.')),
    };
    NoticeBuilder::new(NoticeKind::Warning, "")
        .detail(detail)
        .bold(lead.len()..lead.len() + path.len())
        .icon(Icon::Warn)
        .toast()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shots;
