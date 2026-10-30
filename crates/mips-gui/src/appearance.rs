//! Applying the theme and font sizes from [`Settings`] to the egui style.

use crate::settings::{Settings, ThemeChoice};
use crate::theme::ThemeId;
use eframe::egui::{self, FontFamily, FontId, TextStyle};
use std::collections::BTreeMap;

/// Smallest font size offered (points).
pub const MIN_FONT_SIZE: f32 = 8.0;
/// Largest font size offered (points).
pub const MAX_FONT_SIZE: f32 = 32.0;
/// Font size restored by View ▸ Reset font size.
pub const DEFAULT_FONT_SIZE: f32 = 14.0;

/// Clamp a font size to the supported range (non-finite values become the default).
pub fn clamp_font_size(size: f32) -> f32 {
    if size.is_finite() { size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) } else { DEFAULT_FONT_SIZE }
}

/// The text styles for a body size and a monospace (code) size.
pub fn text_styles(body: f32, mono: f32) -> BTreeMap<TextStyle, FontId> {
    let body = clamp_font_size(body);
    let mono = clamp_font_size(mono);
    [
        (TextStyle::Small, FontId::new((body * 0.75).max(7.0), FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(body, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(body, FontFamily::Proportional)),
        (TextStyle::Heading, FontId::new(body * 1.4, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(mono, FontFamily::Monospace)),
    ]
    .into()
}

/// The egui theme preference for a theme choice (Phosphor lives in the dark style).
pub fn theme_preference(choice: ThemeChoice) -> egui::ThemePreference {
    match choice {
        ThemeChoice::Dark | ThemeChoice::Phosphor => egui::ThemePreference::Dark,
        ThemeChoice::Light => egui::ThemePreference::Light,
        ThemeChoice::System => egui::ThemePreference::System,
    }
}

/// The egui visuals of a theme. Stub → TOKENS: today's egui visuals (Phosphor
/// draws as Dark) until they are built from the palette (SS §1.4).
pub fn visuals(id: ThemeId) -> egui::Visuals {
    // stub → TOKENS
    match id {
        ThemeId::Light => egui::Visuals::light(),
        ThemeId::Dark | ThemeId::Phosphor => egui::Visuals::dark(),
    }
}

/// The theme a choice shows: System follows `ctx.system_theme()` (Dark when unknown).
pub fn theme_id(choice: ThemeChoice, ctx: &egui::Context) -> ThemeId {
    match choice {
        ThemeChoice::Light => ThemeId::Light,
        ThemeChoice::Dark => ThemeId::Dark,
        ThemeChoice::Phosphor => ThemeId::Phosphor,
        ThemeChoice::System => match ctx.system_theme() {
            Some(egui::Theme::Light) => ThemeId::Light,
            _ => ThemeId::Dark,
        },
    }
}

/// The style-relevant part of the settings, to detect when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleKey {
    pub theme: ThemeChoice,
    pub body: f32,
    pub mono: f32,
}

impl StyleKey {
    pub fn of(settings: &Settings) -> Self {
        Self { theme: settings.theme_choice(), body: settings.font_size, mono: settings.code_font_size }
    }
}

/// Apply theme and font sizes to both the dark and light styles.
pub fn apply(ctx: &egui::Context, key: StyleKey) {
    ctx.set_theme(theme_preference(key.theme));
    let styles = text_styles(key.body, key.mono);
    ctx.all_styles_mut(|style| {
        style.text_styles = styles.clone();
        // Slightly roomier buttons than egui's default suit a toolbar-heavy UI.
        style.spacing.button_padding = egui::vec2(6.0, 3.0);
    });
}

/// Change both font sizes by `delta` points (View ▸ font size +/−).
pub fn bump_font_sizes(settings: &mut Settings, delta: f32) {
    settings.font_size = clamp_font_size(settings.font_size + delta);
    settings.code_font_size = clamp_font_size(settings.code_font_size + delta);
}

/// Restore the default font sizes.
pub fn reset_font_sizes(settings: &mut Settings) {
    settings.font_size = DEFAULT_FONT_SIZE;
    settings.code_font_size = DEFAULT_FONT_SIZE;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_follow_sizes() {
        let s = text_styles(16.0, 13.0);
        assert_eq!(s[&TextStyle::Body], FontId::proportional(16.0));
        assert_eq!(s[&TextStyle::Button], FontId::proportional(16.0));
        assert_eq!(s[&TextStyle::Monospace], FontId::monospace(13.0));
        assert_eq!(s[&TextStyle::Small], FontId::proportional(12.0));
        assert!(s[&TextStyle::Heading].size > 16.0);
        assert_eq!(s.len(), 5);
    }

    #[test]
    fn sizes_are_clamped() {
        assert_eq!(clamp_font_size(2.0), MIN_FONT_SIZE);
        assert_eq!(clamp_font_size(100.0), MAX_FONT_SIZE);
        assert_eq!(clamp_font_size(f32::NAN), DEFAULT_FONT_SIZE);
        let mut st = Settings { font_size: 31.0, ..Settings::default() };
        bump_font_sizes(&mut st, 2.0);
        assert_eq!(st.font_size, MAX_FONT_SIZE);
        assert_eq!(st.code_font_size, 16.0);
        reset_font_sizes(&mut st);
        assert_eq!((st.font_size, st.code_font_size), (DEFAULT_FONT_SIZE, DEFAULT_FONT_SIZE));
    }

    #[test]
    fn themes_map() {
        assert_eq!(theme_preference(ThemeChoice::Dark), egui::ThemePreference::Dark);
        assert_eq!(theme_preference(ThemeChoice::Light), egui::ThemePreference::Light);
        assert_eq!(theme_preference(ThemeChoice::System), egui::ThemePreference::System);
        assert_eq!(theme_preference(ThemeChoice::Phosphor), egui::ThemePreference::Dark);
        let ctx = egui::Context::default();
        assert_eq!(theme_id(ThemeChoice::Phosphor, &ctx), ThemeId::Phosphor);
        assert_eq!(theme_id(ThemeChoice::Light, &ctx), ThemeId::Light);
        assert!(!visuals(ThemeId::Light).dark_mode && visuals(ThemeId::Dark).dark_mode);
    }

    #[test]
    fn apply_sets_context_style() {
        let ctx = egui::Context::default();
        apply(&ctx, StyleKey { theme: ThemeChoice::Light, body: 18.0, mono: 15.0 });
        let style = ctx.global_style();
        assert_eq!(style.text_styles[&TextStyle::Body].size, 18.0);
        assert_eq!(style.text_styles[&TextStyle::Monospace].size, 15.0);
        assert!(!style.visuals.dark_mode);
    }
}
