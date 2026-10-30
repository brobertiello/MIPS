//! See what you build: render the real [`MipsApp`] headlessly and save PNGs
//! (PLAN §0 rule 14).
//!
//! A [`Shot`] drives a fresh app in an `egui_kittest` harness with the wgpu
//! renderer. Packages that change visible UI add `#[ignore]` tests named
//! `shots_<package>_…` that render their boards to [`out_dir`], and compare
//! the PNGs with `design/screens/<page>/<Board>.png`. Run them with
//! `cargo test -p mips-gui -- --ignored shots_`; the normal test run skips
//! them. The API of this module is frozen after wave 0.

use crate::app::MipsApp;
use crate::commands::Command;
use crate::examples::EXAMPLES;
use crate::panels::Action;
use eframe::egui;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};

/// Most frames run while waiting for the app to settle (it may keep asking
/// for repaints, e.g. while a program runs).
const MAX_STEPS: u64 = 120;

/// Frames run after a hover, so that tooltips (shown after a delay) appear.
const HOVER_FRAMES: usize = 4;

/// A headless app rendered with wgpu, at 1 pixel per point.
pub struct Shot {
    harness: Harness<'static, MipsApp>,
}

impl Shot {
    /// A fresh app as the app tests build it (no stored state), with the
    /// Welcome window closed, in a `width` × `height` window.
    ///
    /// # Panics
    /// When wgpu finds no graphics adapter on this machine.
    pub fn new(width: f32, height: f32) -> Self {
        let builder = std::panic::catch_unwind(|| {
            Harness::<MipsApp>::builder()
                .with_size(egui::vec2(width, height))
                .with_pixels_per_point(1.0)
                .with_max_steps(MAX_STEPS)
                .wgpu()
        })
        .unwrap_or_else(|_| {
            panic!(
                "shots: wgpu found no usable graphics adapter on this machine, so nothing can be rendered \
                 (it needs a Vulkan, DX12 or Metal driver, or a software rasterizer such as WARP or lavapipe)"
            )
        });
        let mut harness = builder.build_eframe(|cc| MipsApp::new(cc));
        let app = harness.state_mut();
        app.shell.windows.show_welcome = false;
        // The harness switches the context to its own theme (Dark) after the app is created, so
        // let the app apply its own style again on the first frame, as it does at startup.
        app.shell.style_key = None;
        let mut shot = Self { harness };
        shot.settle();
        shot
    }

    /// Set up state directly (settings, theme, document, machine, …), then
    /// run frames until the app is idle.
    pub fn app(&mut self, f: impl FnOnce(&mut MipsApp)) -> &mut Self {
        f(self.harness.state_mut());
        self.settle()
    }

    /// Open the bundled example with this file name (e.g. `factorial.asm`)
    /// the way the Examples menu does, then run frames until idle.
    ///
    /// # Panics
    /// When no bundled example has that name.
    pub fn example(&mut self, name: &str) -> &mut Self {
        let index = EXAMPLES
            .iter()
            .position(|e| e.file_name == name)
            .unwrap_or_else(|| panic!("shots: no bundled example is named {name}"));
        self.harness.state_mut().shell.commands.push(Command::Act(Action::OpenExample(index)));
        self.settle()
    }

    /// Press and release a key with these modifiers, then run frames until idle.
    pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> &mut Self {
        self.harness.key_press_modifiers(modifiers, key);
        self.settle()
    }

    /// Type text into the focused widget, then run frames until idle.
    pub fn type_text(&mut self, text: &str) -> &mut Self {
        self.harness.event(egui::Event::Text(text.to_owned()));
        self.settle()
    }

    /// Move the pointer to `pos` and click there with the primary button,
    /// then run frames until idle. The pointer stays at `pos`.
    pub fn click(&mut self, pos: egui::Pos2) -> &mut Self {
        self.harness.hover_at(pos);
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        self.settle()
    }

    /// Move the pointer to `pos`, then run frames until idle and long enough
    /// for a tooltip to appear.
    pub fn hover(&mut self, pos: egui::Pos2) -> &mut Self {
        self.harness.hover_at(pos);
        self.settle();
        self.frames(HOVER_FRAMES)
    }

    /// Run `n` frames.
    pub fn frames(&mut self, n: usize) -> &mut Self {
        self.harness.run_steps(n);
        self
    }

    /// The last frame, rendered (the pointer, when on screen, is drawn as an arrow).
    ///
    /// # Panics
    /// When rendering fails.
    pub fn image(&mut self) -> image::RgbaImage {
        self.harness.render().unwrap_or_else(|e| panic!("shots: rendering failed: {e}"))
    }

    /// Render the last frame and write it as a PNG to `path`, creating its
    /// folder when needed.
    ///
    /// # Panics
    /// When rendering or writing fails.
    pub fn save(&mut self, path: impl AsRef<Path>) -> &mut Self {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("shots: could not create {}: {e}", dir.display()));
        }
        self.image().save(path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
        self
    }

    /// Run frames until the app asks for no more immediate repaints (or
    /// [`MAX_STEPS`] frames have run).
    fn settle(&mut self) -> &mut Self {
        // Running out of steps is fine: the app may keep repainting (e.g. while a program runs).
        let _ = self.harness.try_run();
        self
    }
}

/// Where a package's shots go: `<workspace root>/target/shots/<package>` (never committed).
pub fn out_dir(package: &str) -> PathBuf {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir.parent().and_then(Path::parent).unwrap_or(crate_dir);
    root.join("target").join("shots").join(package)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ThemePref;

    /// Mean brightness (0–255) of an image.
    fn brightness(image: &image::RgbaImage) -> f64 {
        let sum: u64 = image.pixels().map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])).sum();
        sum as f64 / (3.0 * f64::from(image.width()) * f64::from(image.height()))
    }

    /// The factorial example, assembled and stepped 52 times, in Light and in Dark.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_scaffold_smoke() {
        let mut brightness_of = Vec::new();
        for (theme, name) in [(ThemePref::Light, "light"), (ThemePref::Dark, "dark")] {
            let mut shot = Shot::new(1440.0, 900.0);
            shot.app(|app| app.settings.theme = theme)
                .example("factorial.asm")
                .key(egui::Key::F3, egui::Modifiers::NONE);
            for _ in 0..52 {
                shot.key(egui::Key::F7, egui::Modifiers::NONE);
            }
            shot.app(|app| assert_eq!(app.machine.stats.instructions, 52, "52 instructions stepped"));
            let path = out_dir("scaffold").join(format!("factorial_step52_{name}.png"));
            shot.save(&path);
            let image = shot.image();
            assert_eq!((image.width(), image.height()), (1440, 900));
            let first = *image.get_pixel(0, 0);
            assert!(image.pixels().any(|p| *p != first), "{} is a single colour", path.display());
            brightness_of.push(brightness(&image));
        }
        assert!(brightness_of[0] > brightness_of[1], "Light is brighter than Dark: {brightness_of:?}");
    }
}
