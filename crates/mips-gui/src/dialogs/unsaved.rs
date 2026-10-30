//! The unsaved-changes prompt and the operations that wait for it.

use super::DIALOG_WIDTH;
use eframe::egui::{self, Id, Key, Modifiers, RichText};
use std::path::PathBuf;
use std::time::SystemTime;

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
    /// "… before {verb}?"
    pub fn verb(&self) -> &'static str {
        match self {
            PendingOp::New => "creating a new file",
            PendingOp::Open | PendingOp::OpenPath(_) => "opening another file",
            PendingOp::OpenExample(_) => "opening the example",
            PendingOp::Exit => "quitting",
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

/// The prompt's texts for an operation.
pub fn prompt_texts(op: &PendingOp, cx: &PromptCtx) -> PromptTexts {
    // stub → DIALOGS-A: today's texts.
    PromptTexts {
        title: "Unsaved changes".to_string(),
        sentence: format!("Do you want to save the changes to {} before {}?", cx.file_label, op.verb()),
        consequence: "If you don't save, your changes will be lost.".to_string(),
        primary: "Save".to_string(),
    }
}

/// Show the "save changes?" modal. Returns the choice once made.
pub fn unsaved_prompt(ctx: &egui::Context, op: &PendingOp, cx: &PromptCtx) -> Option<PromptChoice> {
    let texts = prompt_texts(op, cx);
    egui::Modal::new(Id::new("mips-unsaved-prompt"))
        .show(ctx, |ui| {
            ui.set_max_width(DIALOG_WIDTH);
            ui.heading(&texts.title);
            ui.add_space(4.0);
            ui.label(&texts.sentence);
            ui.label(RichText::new(&texts.consequence).weak());
            ui.add_space(8.0);
            let mut choice = None;
            ui.horizontal(|ui| {
                if ui.button(RichText::new(&texts.primary).strong()).clicked() {
                    choice = Some(PromptChoice::Save);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(PromptChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(PromptChoice::Cancel);
                }
            });
            if choice.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                choice = Some(PromptChoice::Cancel);
            }
            choice
        })
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_texts_name_the_file_and_the_operation() {
        let cx =
            PromptCtx { file_label: "a.asm", untitled: false, edits: None, saved_at: None, now: SystemTime::now() };
        let t = prompt_texts(&PendingOp::Exit, &cx);
        assert_eq!(t.sentence, "Do you want to save the changes to a.asm before quitting?");
        assert_eq!((t.title.as_str(), t.primary.as_str()), ("Unsaved changes", "Save"));
    }

    #[test]
    fn pending_op_verbs() {
        assert_eq!(PendingOp::Exit.verb(), "quitting");
        assert_eq!(PendingOp::OpenPath("a.asm".into()).verb(), "opening another file");
        assert_eq!(PendingOp::OpenExample(0).verb(), "opening the example");
        assert_eq!(PendingOp::New.verb(), "creating a new file");
    }
}
