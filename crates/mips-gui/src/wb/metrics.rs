//! Chrome sizes scaled with the text size (SS §2.3).

use eframe::egui::{Context, TextStyle, Ui};

/// Tab underline width (px).
pub const TAB_BAR_W: f32 = 3.0;

/// Chrome dimensions at the current text size, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// `chrome_scale(font_size)`.
    pub s: f32,
    pub header_h: f32,
    pub button_h: f32,
    pub footer_button_h: f32,
    pub small_button_h: f32,
    pub tab_bar_h: f32,
    pub history_h: f32,
    pub status_h: f32,
    pub drawer_h: f32,
    pub code_row_h: f32,
    pub menu_row_h: f32,
    pub menu_sub_row_h: f32,
}

/// `clamp(font_size / 14, 0.85, 1.6)`.
pub fn chrome_scale(font_size: f32) -> f32 {
    (font_size / 14.0).clamp(0.85, 1.6)
}

fn of_sizes(body: f32, mono: f32) -> Metrics {
    let s = chrome_scale(body);
    Metrics {
        s,
        header_h: 56.0 * s,
        button_h: 36.0 * s,
        // The window boards' footer buttons are 34 px tall (R73).
        footer_button_h: 34.0 * s,
        small_button_h: 26.0 * s,
        tab_bar_h: 36.0 * s,
        history_h: 30.0 * s,
        status_h: 34.0 * s,
        drawer_h: 40.0 * s,
        code_row_h: 25.0 * chrome_scale(mono),
        menu_row_h: 28.0 * s,
        menu_sub_row_h: 24.0 * s,
    }
}

/// The metrics of the ui's style.
pub fn metrics(ui: &Ui) -> Metrics {
    let style = ui.style();
    of_sizes(TextStyle::Body.resolve(style).size, TextStyle::Monospace.resolve(style).size)
}

/// The metrics of the context's global style.
pub fn metrics_ctx(ctx: &Context) -> Metrics {
    let style = ctx.global_style();
    of_sizes(TextStyle::Body.resolve(&style).size, TextStyle::Monospace.resolve(&style).size)
}

/// A board width that holds text, in points: `px × font_size / 12.5` (sans)
/// or `px × code_font_size / 13` (mono).
pub fn text_w(ui: &Ui, px: f32, mono: bool) -> f32 {
    let style = ui.style();
    if mono {
        px * TextStyle::Monospace.resolve(style).size / 13.0
    } else {
        px * TextStyle::Body.resolve(style).size / 12.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{self, StyleKey};
    use crate::settings::ThemeChoice;
    use eframe::egui::RawInput;

    #[test]
    fn chrome_scale_is_clamped() {
        assert_eq!(chrome_scale(14.0), 1.0);
        assert_eq!(chrome_scale(8.0), 0.85);
        assert_eq!(chrome_scale(32.0), 1.6);
        assert_eq!(of_sizes(14.0, 14.0).header_h, 56.0);
    }

    #[test]
    fn chrome_scales_with_the_text_size() {
        let m = of_sizes(21.0, 14.0);
        assert_eq!(m.s, 1.5);
        assert_eq!((m.button_h, m.small_button_h, m.tab_bar_h, m.status_h), (54.0, 39.0, 54.0, 51.0));
        assert_eq!((m.menu_row_h, m.menu_sub_row_h), (42.0, 36.0));
        // The code row follows the code size, not the text size.
        assert_eq!(m.code_row_h, 25.0);
        assert_eq!(of_sizes(10.0, 10.0).s, 0.85);
    }

    #[test]
    fn text_w_scales_with_the_font_sizes() {
        for (body, code) in [(14.0, 14.0), (12.5, 13.0), (20.0, 26.0)] {
            let ctx = eframe::egui::Context::default();
            appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body, mono: code });
            let _ = crate::wb::tests::run(&ctx, RawInput::default(), |ui| {
                assert!((text_w(ui, 100.0, false) - 100.0 * body / 12.5).abs() < 1e-3);
                assert!((text_w(ui, 100.0, true) - 100.0 * code / 13.0).abs() < 1e-3);
                assert_eq!(metrics(ui), metrics_ctx(ui.ctx()));
                assert_eq!(metrics(ui).s, chrome_scale(body));
            });
        }
    }
}
