//! Text fields with states (SS §3.9, RB §1.3, WN §1.4).
//!
//! A frameless `TextEdit` inside a painted box: 26 px high (× chrome scale),
//! 8 px side padding (window fields: 10 px inside a 2 px border), the role's font, `btn_radius` corners. The border tells
//! the state: 1 px `border` (normal), 2 px `accent` plus the keyboard focus
//! ring (focus), 2 px `error` / `warn` / `label` (error, warning, waiting for
//! input), and a `raised` box with a `cell_border` line and `disabled` text
//! when disabled.

use super::{TypeRole, focus, metrics};
use crate::theme::{Palette, palette};
use eframe::egui::{
    self, Color32, CornerRadius, Margin, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, vec2,
};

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

/// Height of a field (px, × chrome scale).
pub const FIELD_H: f32 = 26.0;

/// Fill, border and text colour of a field state.
pub fn field_look(state: FieldState, p: &Palette) -> (Color32, Stroke, Color32) {
    match state {
        FieldState::Normal => (p.input_bg, Stroke::new(1.0, p.border), p.ink),
        FieldState::Focus => (p.input_bg, Stroke::new(2.0, p.accent), p.ink),
        FieldState::Error => (p.input_bg, Stroke::new(2.0, p.error), p.ink),
        FieldState::Warn => (p.input_bg, Stroke::new(2.0, p.warn), p.ink),
        FieldState::Waiting => (p.input_bg, Stroke::new(2.0, p.label), p.ink),
        FieldState::Disabled => (p.raised, Stroke::new(1.0, p.disabled_border), p.disabled),
    }
}

/// Height of a field in a dialog (WN §1.4: 32–34 px; px, × chrome scale).
pub const DIALOG_FIELD_H: f32 = 32.0;

/// Side padding of a dock field (SS §3.9: 0 8; px).
pub const FIELD_PAD: f32 = 8.0;
/// Side padding of a window field: the boards' 10 px inside a 2 px border
/// (WN §5.2, R66; px).
pub const DIALOG_FIELD_PAD: f32 = 10.0 + 2.0;

/// Draw a field (`Normal` shows the Focus styling while focused).
pub fn text_field(ui: &mut Ui, field: Field<'_>) -> Response {
    field_with(ui, field, FIELD_H, FIELD_PAD)
}

/// [`text_field`] `height` board px high (× chrome scale), e.g.
/// [`DIALOG_FIELD_H`] for the fields of dialogs and windows (WN §1.4), with
/// the window fields' padding ([`DIALOG_FIELD_PAD`]).
pub fn text_field_h(ui: &mut Ui, field: Field<'_>, height: f32) -> Response {
    field_with(ui, field, height, DIALOG_FIELD_PAD)
}

fn field_with(ui: &mut Ui, field: Field<'_>, height: f32, pad: f32) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = super::text::font(ui, field.role);
    let height = height * s;
    let width = field.width.unwrap_or_else(|| ui.available_width()).max(height);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let disabled = field.state == FieldState::Disabled || !ui.is_enabled();
    let state = if disabled { FieldState::Disabled } else { field.state };
    let (fill, _, text_color) = field_look(state, &p);
    let radius = CornerRadius::same(p.btn_radius);
    ui.painter().rect_filled(rect, radius, fill);

    let pad = pad * s;
    let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let inner = Rect::from_center_size(rect.center(), vec2((width - 2.0 * pad).max(1.0), row));
    let hint = RichText::new(field.hint).font(font.clone()).color(if disabled { p.disabled } else { p.faint });
    let edit = egui::TextEdit::singleline(field.text)
        .id_salt(field.id_salt)
        .font(font)
        .text_color(text_color)
        .hint_text(hint)
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(inner.width())
        .interactive(!disabled);
    // Placed inside the box already allocated (`put` would move the cursor back).
    let response = ui.place(inner, edit);

    let shown = if state == FieldState::Normal && response.has_focus() { FieldState::Focus } else { state };
    let (_, border, _) = field_look(shown, &p);
    ui.painter().rect_stroke(rect, radius, border, StrokeKind::Inside);
    if response.has_focus() {
        focus::ring_part(ui, &response, rect);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn field_states_use_their_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(field_look(FieldState::Normal, &p), (p.input_bg, Stroke::new(1.0, p.border), p.ink));
            assert_eq!(field_look(FieldState::Focus, &p).1, Stroke::new(2.0, p.accent));
            assert_eq!(field_look(FieldState::Error, &p).1, Stroke::new(2.0, p.error));
            assert_eq!(field_look(FieldState::Warn, &p).1, Stroke::new(2.0, p.warn));
            assert_eq!(field_look(FieldState::Waiting, &p).1, Stroke::new(2.0, p.label));
            assert_eq!(
                field_look(FieldState::Disabled, &p),
                (p.raised, Stroke::new(1.0, p.disabled_border), p.disabled)
            );
        }
    }

    /// R66: a window field keeps its text 10 px inside a 2 px border; a dock
    /// field 8 px from its edge.
    #[test]
    fn window_fields_have_the_boards_padding() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let (mut a, mut b) = (String::from("data.txt"), String::from("data.txt"));
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            let field = |text, salt: &str| Field {
                text,
                id_salt: egui::Id::new(("wb-pad-field", salt.to_owned())),
                width: Some(200.0),
                hint: "",
                state: FieldState::Normal,
                role: TypeRole::Mono,
            };
            let dialog = text_field_h(ui, field(&mut a, "dialog"), DIALOG_FIELD_H);
            assert_eq!(dialog.rect.width().round(), 200.0 - 2.0 * 12.0);
            let dock = text_field(ui, field(&mut b, "dock"));
            assert_eq!(dock.rect.width().round(), 200.0 - 2.0 * 8.0);
        });
    }

    #[test]
    fn a_field_edits_its_text_and_shows_focus() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let mut text = String::from("$sp");
        let id = egui::Id::new("wb-test-field");
        let run = |ctx: &egui::Context, text: &mut String| {
            let mut response = None;
            let out = crate::wb::tests::run(ctx, egui::RawInput::default(), |ui| {
                let field = Field {
                    text,
                    id_salt: id,
                    width: Some(150.0),
                    hint: "address",
                    state: FieldState::Normal,
                    role: TypeRole::Mono,
                };
                response = Some(text_field(ui, field));
            });
            (response.unwrap(), out)
        };
        let (response, out) = run(&ctx, &mut text);
        assert_eq!(response.rect.width().round(), 150.0 - 16.0);
        // The box is FIELD_H high (its 1 px border is the outermost rect).
        let border = Stroke::new(1.0, crate::theme::palette_ctx(&ctx).border);
        let boxes: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.stroke == border => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(boxes.len(), 1, "{boxes:?}");
        assert_eq!((boxes[0].width(), boxes[0].height()), (150.0, FIELD_H));
        response.request_focus();
        let (response, out) = run(&ctx, &mut text);
        assert!(response.has_focus());
        // The focused field's border is the 2 px accent stroke.
        let palette = crate::theme::palette_ctx(&ctx);
        let accent_border = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::Rect(r) => r.stroke == Stroke::new(2.0, palette.accent),
            _ => false,
        });
        assert!(accent_border);
        assert_eq!(text, "$sp");
    }
}
