//! A small in-place editor for register and memory values (shared by the
//! Registers and Memory panels).
//!
//! Double-clicking a value opens a single-line text box pre-filled with the
//! current value and fully selected. Enter commits, Escape cancels, and
//! clicking elsewhere commits if the text is valid.

use crate::theme;
use eframe::egui;

/// State of an open in-place edit of the value identified by `K`.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineEdit<K> {
    /// What is being edited.
    pub key: K,
    /// The text typed so far.
    pub text: String,
    /// Why the last commit attempt failed.
    pub error: Option<String>,
    /// Focus (and select all) on the next frame the editor is shown.
    focus_pending: bool,
}

impl<K> InlineEdit<K> {
    /// Start editing `key` with `text` pre-filled (and selected).
    pub fn new(key: K, text: String) -> Self {
        Self { key, text, error: None, focus_pending: true }
    }

    /// Give the editor keyboard focus again (e.g. after a rejected Enter) so
    /// the user can correct the text.
    pub fn refocus(&mut self, error: String) {
        self.error = Some(error);
        self.focus_pending = true;
    }
}

/// What happened to an inline editor this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditEvent {
    /// Still editing.
    Pending,
    /// The user wants to apply the text. `by_enter` is false when the editor
    /// lost focus because the user clicked elsewhere.
    Commit { by_enter: bool },
    /// The user pressed Escape.
    Cancel,
}

/// Draw the editor for `edit`, either in the current layout (`rect = None`)
/// or exactly over `rect`, and report what the user did.
pub fn show_inline_editor<K>(
    ui: &mut egui::Ui,
    rect: Option<egui::Rect>,
    width: f32,
    edit: &mut InlineEdit<K>,
) -> EditEvent {
    let pal = theme::palette(ui);
    let mut te = egui::TextEdit::singleline(&mut edit.text)
        .font(egui::TextStyle::Monospace)
        .desired_width(width)
        .margin(egui::Margin::symmetric(2, 0));
    if edit.error.is_some() {
        te = te.text_color(pal.error);
    }
    let output = match rect {
        Some(r) => ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| te.show(ui)).inner,
        None => te.show(ui),
    };
    let response = output.response.response.clone();
    let hint = match &edit.error {
        Some(e) => format!("{e}\n\nEnter = apply, Esc = cancel."),
        None => "Enter = apply, Esc = cancel.".to_string(),
    };
    let response = response.on_hover_text(hint);

    if edit.focus_pending {
        edit.focus_pending = false;
        response.request_focus();
        let mut state = output.state;
        let len = edit.text.chars().count();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(len),
        )));
        state.store(ui.ctx(), response.id);
        return EditEvent::Pending;
    }
    if response.changed() {
        edit.error = None;
    }
    if response.lost_focus() {
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if escape {
            return EditEvent::Cancel;
        }
        return EditEvent::Commit { by_enter: enter };
    }
    EditEvent::Pending
}
