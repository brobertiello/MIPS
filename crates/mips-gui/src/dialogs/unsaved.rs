//! The unsaved-changes prompt and the operations that wait for it (WN §7,
//! WA §3.3.11).
//!
//! A 480 px modal on the normal scrim: "Save changes to {file}?", a sentence
//! naming the command and the unsaved edits ("You’re quitting MIPS/LAB.
//! fact.asm has 6 unsaved edits since 10:38."), the consequence in `muted`,
//! and Cancel (secondary) · Don’t save (emphasis) · the primary verb ("Save &
//! quit"; "Save as & quit…" for a never-saved document). Focus starts on the
//! primary; Esc cancels; the backdrop does nothing. [`prompt_texts`] builds
//! the texts; `resolve_prompt` (app/files.rs) acts on the choice.

use super::syscall::shell::{self, DialogSpec};
use crate::examples::EXAMPLES;
use crate::header::APP_BRAND;
use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::text;
use crate::wb::window::Scrim;
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Id, Key, Modifiers, Sense, Ui, WidgetInfo, WidgetType, vec2};
use std::ops::Range;
use std::path::PathBuf;
use std::time::SystemTime;

/// Width of the prompt (board px, WN §7).
pub const PROMPT_W: f32 = 480.0;

/// The secondary button that drops the edits.
pub const DONT_SAVE: &str = "Don’t save";

/// An operation waiting for the unsaved-changes prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum PendingOp {
    New,
    /// Show the open-file dialog.
    Open,
    OpenPath(PathBuf),
    OpenExample(usize),
    Exit,
}

impl PendingOp {
    /// What the command does, for the status bar ("… before {verb}").
    pub fn verb(&self) -> &'static str {
        match self {
            PendingOp::New => "creating a new file",
            PendingOp::Open | PendingOp::OpenPath(_) => "opening another file",
            PendingOp::OpenExample(_) => "opening the example",
            PendingOp::Exit => "quitting",
        }
    }

    /// The verb on the primary button ("Save & {verb}").
    fn button_verb(&self) -> &'static str {
        match self {
            PendingOp::New => "start new",
            PendingOp::Open | PendingOp::OpenPath(_) => "open",
            PendingOp::OpenExample(_) => "open example",
            PendingOp::Exit => "quit",
        }
    }
}

/// The user's answer to the unsaved-changes prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptChoice {
    Save,
    Discard,
    Cancel,
}

/// What the prompt says about the document.
pub struct PromptCtx<'a> {
    pub file_label: &'a str,
    pub untitled: bool,
    /// Unsaved edits (changed-line hunks), when known.
    pub edits: Option<u64>,
    pub saved_at: Option<SystemTime>,
    pub now: SystemTime,
}

/// The prompt's texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptTexts {
    pub title: String,
    pub sentence: String,
    pub consequence: String,
    /// The primary button's label.
    pub primary: String,
}

/// "6 unsaved edits", "1 unsaved edit"; `None` when the count is unknown (a
/// restored draft) or zero.
fn edits_phrase(edits: Option<u64>) -> Option<String> {
    match edits? {
        0 => None,
        1 => Some("1 unsaved edit".to_string()),
        n => Some(format!("{} unsaved edits", group_thousands(n))),
    }
}

/// When the document was last saved or opened: "10:38" today, else
/// "yesterday" or "Mar 3"; `None` without a local clock.
fn since_label(saved_at: SystemTime, now: SystemTime) -> Option<String> {
    let label = crate::clock::day_label(saved_at, now)?;
    Some(label.strip_prefix("today ").map(str::to_string).unwrap_or(label))
}

/// The file name a command opens, as shown in the sentence.
fn opened_name(op: &PendingOp) -> Option<String> {
    match op {
        PendingOp::OpenPath(path) => Some(crate::files::display_name(path)),
        _ => None,
    }
}

/// The prompt's texts for an operation (WN §7 table): Exit / New / Open /
/// OpenPath / OpenExample, for a saved or never-saved document, with the edit
/// count and time when known.
pub fn prompt_texts(op: &PendingOp, cx: &PromptCtx) -> PromptTexts {
    let file = cx.file_label;
    let edits = edits_phrase(cx.edits);
    let since = edits.as_ref().and(cx.saved_at).and_then(|t| since_label(t, cx.now));
    let state = |with_time: bool| match (&edits, &since) {
        (Some(e), Some(t)) if with_time => format!("{file} has {e} since {t}."),
        (Some(e), _) => format!("{file} has {e}."),
        (None, _) => format!("{file} has unsaved changes."),
    };
    let keeps_open = format!("If you don’t save, the edits are gone. Cancel (Esc) keeps {file} open.");
    let (sentence, consequence) = match op {
        PendingOp::Exit => (
            format!("You’re quitting {APP_BRAND}. {}", state(true)),
            "If you don’t save, the edits are gone — the draft isn’t brought back next time. Cancel (Esc) keeps \
             the window open."
                .to_string(),
        ),
        PendingOp::New => (format!("You’re starting a new program from the template. {}", state(false)), keeps_open),
        PendingOp::Open => (format!("You’re opening another file. {}", state(true)), keeps_open),
        PendingOp::OpenPath(_) => {
            let name = opened_name(op).unwrap_or_default();
            (format!("You’re opening {name}. {}", state(true)), keeps_open)
        }
        PendingOp::OpenExample(i) => {
            let sentence = match EXAMPLES.get(*i) {
                Some(example) => {
                    format!("You’re opening the example “{}”. It replaces what’s in the editor.", example.title)
                }
                None => "You’re opening an example. It replaces what’s in the editor.".to_string(),
            };
            (sentence, keeps_open)
        }
    };
    let verb = op.button_verb();
    let (consequence, primary) = if cx.untitled {
        (
            format!("{consequence} Saving asks for a file name first; cancelling that cancels the whole command."),
            format!("Save as & {verb}…"),
        )
    } else {
        (consequence, format!("Save & {verb}"))
    };
    PromptTexts { title: format!("Save changes to {file}?"), sentence, consequence, primary }
}

/// The byte range of the sentence drawn bold: the name of the file being
/// opened (WbWriteUnsaved: "You’re opening **lab2.asm**.").
pub fn sentence_bold(op: &PendingOp, texts: &PromptTexts) -> Option<Range<usize>> {
    let name = opened_name(op).filter(|n| !n.is_empty())?;
    let prefix = "You’re opening ";
    let start = texts.sentence.strip_prefix(prefix).filter(|rest| rest.starts_with(&name)).map(|_| prefix.len())?;
    Some(start..start + name.len())
}

/// The sentence (Body13 in `body`, the bold range in 600 `ink`).
fn sentence(ui: &mut Ui, texts: &PromptTexts, bold: Option<Range<usize>>) {
    let p = palette(ui);
    let width = ui.available_width();
    let plain = text::format(ui, TypeRole::Body13, p.body);
    let strong = egui::TextFormat {
        font_id: text::font_weighted(ui, TypeRole::Body13, text::Weight::SemiBold),
        color: p.ink,
        ..plain.clone()
    };
    let s = texts.sentence.as_str();
    let runs = match bold.filter(|r| s.get(r.clone()).is_some()) {
        Some(r) => vec![(&s[..r.start], plain.clone()), (&s[r.clone()], strong), (&s[r.end..], plain)],
        None => vec![(s, plain)],
    };
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(width));
    let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y), Sense::hover());
    laid.paint(ui.painter(), rect.min, p.body);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, s));
}

/// Show the "save changes?" modal. Returns the choice once made.
pub fn unsaved_prompt(ctx: &egui::Context, op: &PendingOp, cx: &PromptCtx) -> Option<PromptChoice> {
    let texts = prompt_texts(op, cx);
    let bold = sentence_bold(op, &texts);
    let spec = DialogSpec {
        id: Id::new("mips-unsaved-prompt"),
        width: PROMPT_W,
        scrim: Scrim::Normal,
        caption: None,
        title: &texts.title,
        title_role: TypeRole::H2,
        tag: None,
        title_pad: vec2(18.0, 14.0),
    };
    let shown = shell::show(ctx, spec, |ui, first| {
        shell::padded(ui, vec2(18.0, 14.0), |ui| {
            let p = palette(ui);
            sentence(ui, &texts, bold);
            ui.add_space(10.0 * metrics(ui).s);
            let width = ui.available_width();
            let laid =
                text::glyph_text(ui, TypeRole::Body, &texts.consequence, p.muted, TextWrapping::wrap_at_width(width));
            let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y), Sense::hover());
            laid.paint(ui.painter(), rect.min, p.muted);
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &texts.consequence));
        });
        let mut choice = None;
        shell::footer(ui, vec2(18.0, 12.0), |ui| {
            let button = |label| WbButton::new(label).size(ButtonSize::Footer);
            let primary = button(&texts.primary).kind(ButtonKind::Accent).show(ui);
            if first {
                primary.request_focus();
            }
            let discard = button(DONT_SAVE).kind(ButtonKind::Emphasis).show(ui);
            let cancel = button("Cancel").kind(ButtonKind::Secondary).show(ui);
            if primary.clicked() {
                choice = Some(PromptChoice::Save);
            } else if discard.clicked() {
                choice = Some(PromptChoice::Discard);
            } else if cancel.clicked() {
                choice = Some(PromptChoice::Cancel);
            }
        });
        choice
    });
    let mut choice = shown.inner;
    if choice.is_none() && shown.top && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        choice = Some(PromptChoice::Cancel);
    }
    choice
}

#[cfg(test)]
mod tests;
