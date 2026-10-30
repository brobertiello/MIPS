//! Text fields with states (SS §3.9, RB §1.3).
//!
//! Stub → KIT: a plain single-line `TextEdit`.

use super::TypeRole;
use eframe::egui::{self, Response, Ui};

/// The look of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldState {
    Normal,
    Focus,
    Error,
    Warn,
    Waiting,
    Disabled,
}

/// A single-line field.
pub struct Field<'a> {
    pub text: &'a mut String,
    pub id_salt: egui::Id,
    pub width: Option<f32>,
    pub hint: &'a str,
    pub state: FieldState,
    pub role: TypeRole,
}

/// Draw a field (`Normal` shows the Focus styling while focused).
pub fn text_field(ui: &mut Ui, field: Field<'_>) -> Response {
    // stub → KIT: the state styling.
    let font = super::text::font(ui, field.role);
    let mut edit = egui::TextEdit::singleline(field.text).id_salt(field.id_salt).hint_text(field.hint).font(font);
    if let Some(width) = field.width {
        edit = edit.desired_width(width);
    }
    ui.add_enabled(field.state != FieldState::Disabled, edit)
}
