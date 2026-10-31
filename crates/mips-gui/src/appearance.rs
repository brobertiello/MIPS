//! Applying the theme and font sizes from [`Settings`] to the egui style
//! (SS §1.4): egui visuals built from the palette, one style per egui theme.

use crate::settings::{Settings, ThemeChoice};
use crate::theme::ThemeId;
use eframe::egui::style::{HandleShape, WidgetVisuals};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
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

/// The text styles of a theme: Phosphor sets Small, Body, Button and Heading
/// in the monospace family too ("IBM Plex Mono for every text role", SS §2.2),
/// keeping their sizes.
pub fn theme_text_styles(id: ThemeId, body: f32, mono: f32) -> BTreeMap<TextStyle, FontId> {
    let mut styles = text_styles(body, mono);
    if id == ThemeId::Phosphor {
        for font in styles.values_mut() {
            font.family = FontFamily::Monospace;
        }
    }
    styles
}

/// The egui theme preference for a theme choice (Phosphor lives in the dark style).
pub fn theme_preference(choice: ThemeChoice) -> egui::ThemePreference {
    match choice {
        ThemeChoice::Dark | ThemeChoice::Phosphor => egui::ThemePreference::Dark,
        ThemeChoice::Light => egui::ThemePreference::Light,
        ThemeChoice::System => egui::ThemePreference::System,
    }
}

/// The egui visuals of a theme, built from its palette (SS §1.4).
pub fn visuals(id: ThemeId) -> egui::Visuals {
    let p = id.palette();
    let mut v = if id == ThemeId::Light { egui::Visuals::light() } else { egui::Visuals::dark() };
    let radius = CornerRadius::same(p.radius);
    let btn_radius = CornerRadius::same(p.btn_radius);
    let btn_stroke = Stroke::new(p.btn_border_w, p.btn_border);
    let widget = |bg: Color32, bg_stroke: Stroke, corner_radius: CornerRadius| WidgetVisuals {
        bg_fill: bg,
        weak_bg_fill: bg,
        bg_stroke,
        corner_radius,
        fg_stroke: Stroke::new(1.0, p.ink),
        expansion: 0.0,
    };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.input_bg;
    v.text_edit_bg_color = Some(p.input_bg);
    v.faint_bg_color = p.raised;
    v.code_bg_color = p.field;
    v.window_stroke = p.frame;
    v.window_corner_radius = radius;
    v.menu_corner_radius = radius;
    v.window_shadow = p.shadow;
    v.popup_shadow = p.shadow_menu;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.weak_text_color = Some(p.muted);
    // Selected rows and text: accent on these fills is 4.57 (Light) and 4.89 (Dark).
    v.selection.bg_fill = match id {
        ThemeId::Light => p.cell_border,
        ThemeId::Dark => p.raised,
        ThemeId::Phosphor => p.field,
    };
    v.selection.stroke = Stroke::new(2.0, p.accent);
    // Separators and indent lines take the dashed-rule colour.
    v.widgets.noninteractive = widget(p.panel, Stroke::new(1.0, p.dashed), radius);
    v.widgets.inactive = widget(p.btn_bg, btn_stroke, btn_radius);
    v.widgets.hovered = widget(p.btn_hover, btn_stroke, btn_radius);
    v.widgets.active = widget(p.field, btn_stroke, btn_radius);
    v.widgets.open = widget(p.raised, btn_stroke, btn_radius);
    // The caret is the accent colour; Phosphor's accent is near-white, so its caret is the green ink.
    v.text_cursor.stroke = Stroke::new(2.0, if id == ThemeId::Phosphor { p.ink } else { p.accent });
    v.handle_shape = match id {
        ThemeId::Dark => HandleShape::Circle,
        ThemeId::Light | ThemeId::Phosphor => HandleShape::Rect { aspect_ratio: 0.5 },
    };
    v.striped = false;
    v
}

/// The theme a choice shows: System follows `ctx.system_theme()` (Dark when unknown).
#[cfg(test)]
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

/// Apply theme and font sizes to both the dark and light styles: the light
/// style gets the Light visuals; the dark style gets the Dark visuals, or the
/// Phosphor visuals and monospace text styles when Phosphor is chosen. Both
/// styles are always set, so System follows the OS theme without another call.
/// No font reload happens here (fonts are installed once, before the first pass).
pub fn apply(ctx: &egui::Context, key: StyleKey) {
    ctx.set_theme(theme_preference(key.theme));
    let dark = if key.theme == ThemeChoice::Phosphor { ThemeId::Phosphor } else { ThemeId::Dark };
    for (theme, id) in [(egui::Theme::Light, ThemeId::Light), (egui::Theme::Dark, dark)] {
        let styles = theme_text_styles(id, key.body, key.mono);
        ctx.style_mut_of(theme, |style| {
            style.visuals = visuals(id);
            style.text_styles = styles;
            // Slightly roomier buttons than egui's default suit a toolbar-heavy UI.
            style.spacing.button_padding = egui::vec2(6.0, 3.0);
        });
    }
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
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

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
        assert_eq!(theme_id(ThemeChoice::Dark, &ctx), ThemeId::Dark);
        assert!(!visuals(ThemeId::Light).dark_mode && visuals(ThemeId::Dark).dark_mode);
        assert!(visuals(ThemeId::Phosphor).dark_mode);
    }

    #[test]
    fn visuals_follow_theme() {
        for (id, p) in [(ThemeId::Light, &LIGHT), (ThemeId::Dark, &DARK), (ThemeId::Phosphor, &PHOSPHOR)] {
            let v = visuals(id);
            assert_eq!(v.panel_fill, p.panel, "{id:?}");
            assert_eq!(v.window_fill, p.panel);
            assert_eq!(v.extreme_bg_color, p.input_bg);
            assert_eq!(v.text_edit_bg_color, Some(p.input_bg));
            assert_eq!(v.faint_bg_color, p.raised);
            assert_eq!(v.code_bg_color, p.field);
            assert_eq!(v.window_stroke, p.frame);
            assert_eq!(v.window_corner_radius, CornerRadius::same(p.radius));
            assert_eq!(v.window_shadow, p.shadow);
            assert_eq!(v.popup_shadow, p.shadow_menu);
            assert_eq!(v.hyperlink_color, p.accent);
            assert_eq!(v.weak_text_color, Some(p.muted));
            assert_eq!((v.warn_fg_color, v.error_fg_color), (p.warn, p.error));
            assert_eq!(v.widgets.noninteractive.fg_stroke.color, p.ink);
            assert_eq!(v.widgets.noninteractive.bg_stroke.color, p.dashed);
            assert_eq!(v.widgets.inactive.weak_bg_fill, p.btn_bg);
            assert_eq!(v.widgets.inactive.bg_stroke, Stroke::new(p.btn_border_w, p.btn_border));
            assert_eq!(v.widgets.hovered.weak_bg_fill, p.btn_hover);
            assert_eq!(v.widgets.active.bg_fill, p.field);
            assert_eq!(v.widgets.open.bg_fill, p.raised);
            assert_eq!(v.widgets.inactive.corner_radius, CornerRadius::same(p.btn_radius));
            assert_eq!(v.selection.stroke, Stroke::new(2.0, p.accent));
            assert!(!v.striped);
        }
        // SS §1.4: frame width 2 / 1 / 1 and shadow offsets.
        let widths: Vec<f32> =
            [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor].map(|id| visuals(id).window_stroke.width).to_vec();
        assert_eq!(widths, [2.0, 1.0, 1.0]);
        assert_eq!(visuals(ThemeId::Light).window_shadow.offset, [8, 8]);
        assert_eq!(visuals(ThemeId::Dark).window_shadow.offset, [0, 8]);
        assert_eq!(visuals(ThemeId::Phosphor).window_shadow.offset, [0, 0]);
        assert_eq!(visuals(ThemeId::Light).selection.bg_fill, LIGHT.cell_border);
        assert_eq!(visuals(ThemeId::Dark).handle_shape, HandleShape::Circle);
        assert_eq!(visuals(ThemeId::Phosphor).text_cursor.stroke.color, PHOSPHOR.ink);
    }

    #[test]
    fn phosphor_text_is_mono() {
        let s = theme_text_styles(ThemeId::Phosphor, 16.0, 13.0);
        for style in [TextStyle::Small, TextStyle::Body, TextStyle::Button, TextStyle::Heading, TextStyle::Monospace] {
            assert_eq!(s[&style].family, FontFamily::Monospace, "{style:?}");
        }
        assert_eq!((s[&TextStyle::Body].size, s[&TextStyle::Monospace].size), (16.0, 13.0));
        for id in [ThemeId::Light, ThemeId::Dark] {
            assert_eq!(theme_text_styles(id, 16.0, 13.0), text_styles(16.0, 13.0));
        }
        // Applied: the dark style is mono, the light style keeps proportional text.
        let ctx = egui::Context::default();
        apply(&ctx, StyleKey { theme: ThemeChoice::Phosphor, body: 14.0, mono: 14.0 });
        assert_eq!(ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].family, FontFamily::Monospace);
        assert_eq!(ctx.style_of(egui::Theme::Light).text_styles[&TextStyle::Body].family, FontFamily::Proportional);
        apply(&ctx, StyleKey { theme: ThemeChoice::Dark, body: 14.0, mono: 14.0 });
        assert_eq!(ctx.style_of(egui::Theme::Dark).text_styles[&TextStyle::Body].family, FontFamily::Proportional);
    }

    #[test]
    fn apply_sets_context_style() {
        let ctx = egui::Context::default();
        apply(&ctx, StyleKey { theme: ThemeChoice::Light, body: 18.0, mono: 15.0 });
        let style = ctx.global_style();
        assert_eq!(style.text_styles[&TextStyle::Body].size, 18.0);
        assert_eq!(style.text_styles[&TextStyle::Monospace].size, 15.0);
        assert!(!style.visuals.dark_mode);
        assert_eq!(style.visuals.panel_fill, LIGHT.panel);
        // Both styles are always set, so System can switch without another call.
        assert_eq!(ctx.style_of(egui::Theme::Dark).visuals.panel_fill, DARK.panel);

        apply(&ctx, StyleKey { theme: ThemeChoice::Phosphor, body: 14.0, mono: 14.0 });
        let style = ctx.global_style();
        assert!(style.visuals.dark_mode);
        assert_eq!(ThemeId::from_visuals(&style.visuals), ThemeId::Phosphor);
        assert_eq!(crate::theme::palette_ctx(&ctx).id, ThemeId::Phosphor);
        assert_eq!(style.text_styles[&TextStyle::Button].family, FontFamily::Monospace);
        assert_eq!(style.spacing.button_padding, egui::vec2(6.0, 3.0));
        assert_eq!(ctx.style_of(egui::Theme::Light).visuals.panel_fill, LIGHT.panel);

        apply(&ctx, StyleKey { theme: ThemeChoice::Dark, body: 14.0, mono: 14.0 });
        assert_eq!(crate::theme::palette_ctx(&ctx).id, ThemeId::Dark);
        // A plain `set_theme` (as many tests do) switches between the two installed styles.
        ctx.set_theme(egui::Theme::Light);
        assert_eq!(crate::theme::palette_ctx(&ctx).id, ThemeId::Light);
    }
}

/// Renders of the real app in the three themes (PLAN §0 rule 14), to compare
/// with `design/screens/2-system/SysRunDark.png`, `SysRunPhosphor.png` and the
/// colour tokens of `SysDesign{Light,Dark,Phosphor}.png`.
#[cfg(test)]
mod shots {
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use eframe::egui::{Key, Modifiers};

    const THEMES: [(ThemeChoice, &str); 3] =
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

    /// The factorial example assembled and stepped 52 times (the SysRun boards' state).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_tokens_run_step52() {
        for (theme, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
            for _ in 0..52 {
                shot.key(Key::F7, Modifiers::NONE);
            }
            shot.save(out_dir("tokens").join(format!("run_step52_{name}.png")));
        }
    }

    /// The Write stage with the default program, at the 1024 px narrow width too.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_tokens_write() {
        for (theme, name) in THEMES {
            for (w, h) in [(1440.0, 900.0), (1024.0, 700.0)] {
                let mut shot = Shot::new(w, h);
                shot.app(|app| app.settings.set_theme_choice(theme));
                shot.save(out_dir("tokens").join(format!("write_{w}_{name}.png")));
            }
        }
    }
}
