//! The font hook (SS §2.1): named font families for the type roles' weights,
//! IBM Plex Sans / Mono when the TTFs are bundled, else copies of egui's fonts.
//!
//! `build.rs` sets `cfg(mips_plex_fonts)` only when all seven files of
//! [`PLEX_FILES`] exist in `crates/mips-gui/assets/fonts` (see the README
//! there), so a checkout without them builds and runs on egui's defaults.
//!
//! Without Plex the named families are copies of egui's proportional and
//! monospace lists, so weights 500, 600 and 700 look the same as 400: bold
//! syntax and headings lose their weight until the TTFs are added (accepted,
//! PLAN §3 C3).

use eframe::egui::{self, FontDefinitions, FontFamily};

pub const SANS_500: &str = "sans-500";
pub const SANS_600: &str = "sans-600";
pub const SANS_700: &str = "sans-700";
pub const MONO_500: &str = "mono-500";
pub const MONO_600: &str = "mono-600";

/// Whether the IBM Plex fonts are compiled in (`build.rs` sets the cfg when all seven TTFs exist).
pub const PLEX_BUNDLED: bool = cfg!(mips_plex_fonts);

/// The seven Plex files `build.rs` looks for in `assets/fonts` (SIL OFL 1.1).
#[cfg(test)]
pub const PLEX_FILES: [&str; 7] = [
    "IBMPlexSans-Regular.ttf",
    "IBMPlexSans-Medium.ttf",
    "IBMPlexSans-SemiBold.ttf",
    "IBMPlexSans-Bold.ttf",
    "IBMPlexMono-Regular.ttf",
    "IBMPlexMono-Medium.ttf",
    "IBMPlexMono-SemiBold.ttf",
];

/// The named families and whether each is a monospace weight.
const NAMED: [(&str, bool); 5] =
    [(SANS_500, false), (SANS_600, false), (SANS_700, false), (MONO_500, true), (MONO_600, true)];

/// The font data of each bundled Plex face, by font name (`plex-sans-400`, …).
#[cfg(mips_plex_fonts)]
fn plex_faces() -> [(&'static str, &'static [u8]); 7] {
    macro_rules! ttf {
        ($file:literal) => {
            include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/", $file)).as_slice()
        };
    }
    [
        ("plex-sans-400", ttf!("IBMPlexSans-Regular.ttf")),
        ("plex-sans-500", ttf!("IBMPlexSans-Medium.ttf")),
        ("plex-sans-600", ttf!("IBMPlexSans-SemiBold.ttf")),
        ("plex-sans-700", ttf!("IBMPlexSans-Bold.ttf")),
        ("plex-mono-400", ttf!("IBMPlexMono-Regular.ttf")),
        ("plex-mono-500", ttf!("IBMPlexMono-Medium.ttf")),
        ("plex-mono-600", ttf!("IBMPlexMono-SemiBold.ttf")),
    ]
}

/// Add the bundled Plex faces to the font data.
#[cfg(mips_plex_fonts)]
fn add_plex(defs: &mut FontDefinitions) {
    for (name, bytes) in plex_faces() {
        defs.font_data.insert(name.to_owned(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
    }
}

/// Without the TTFs there is nothing to add.
#[cfg(not(mips_plex_fonts))]
fn add_plex(_defs: &mut FontDefinitions) {}

/// The first font of each family: the Plex face when bundled, none otherwise.
fn primary_font(family: &FontFamily) -> Option<&'static str> {
    if !PLEX_BUNDLED {
        return None;
    }
    Some(match family {
        FontFamily::Proportional => "plex-sans-400",
        FontFamily::Monospace => "plex-mono-400",
        FontFamily::Name(name) => match name.as_ref() {
            SANS_500 => "plex-sans-500",
            SANS_600 => "plex-sans-600",
            SANS_700 => "plex-sans-700",
            MONO_500 => "plex-mono-500",
            MONO_600 => "plex-mono-600",
            _ => return None,
        },
    })
}

/// egui's default fonts plus the named families (SS §2.1 family table). egui's
/// own fonts stay at the end of every list, so symbols and emoji keep rendering.
pub fn definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    add_plex(&mut defs);
    let proportional = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let monospace = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    for (name, mono) in NAMED {
        let base = if mono { &monospace } else { &proportional };
        defs.families.insert(FontFamily::Name(name.into()), base.clone());
    }
    for (family, list) in &mut defs.families {
        if let Some(first) = primary_font(family) {
            list.insert(0, first.to_owned());
        }
    }
    defs
}

/// Register the named families (and Plex, when bundled) with `ctx.set_fonts`.
///
/// Call it **before the first pass** (`MipsApp::new`, harness setup), never
/// mid-pass: `Context::set_fonts` only takes effect at the start of the next
/// pass, and laying out text in a `FontFamily::Name` that the live fonts do
/// not bind panics ("is not bound to any fonts"). Code that picks a named
/// family checks [`installed`] first.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(definitions());
}

/// True only when the live font definitions bind every named family. Reads
/// the fonts the context uses right now (never a marker), so it is false
/// before the first pass and until the pass after [`install`].
pub fn installed(ctx: &egui::Context) -> bool {
    // The context has no fonts before its first pass (and `Context::fonts` panics then).
    if ctx.cumulative_pass_nr() == 0 {
        return false;
    }
    ctx.fonts(|f| {
        let families = &f.definitions().families;
        NAMED.iter().all(|(name, _)| families.get(&FontFamily::Name((*name).into())).is_some_and(|l| !l.is_empty()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Color32, FontId};

    fn pass(ctx: &egui::Context) {
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    }

    fn every_family() -> Vec<FontFamily> {
        let mut families = vec![FontFamily::Proportional, FontFamily::Monospace];
        families.extend(NAMED.iter().map(|(name, _)| FontFamily::Name((*name).into())));
        families
    }

    #[test]
    fn named_families_always_registered() {
        let ctx = egui::Context::default();
        install(&ctx);
        pass(&ctx);
        assert!(installed(&ctx));
        for family in every_family() {
            let galley = ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    "fact: addi $sp, -8 · “ok” …".into(),
                    FontId::new(14.0, family.clone()),
                    Color32::WHITE,
                )
            });
            assert!(galley.size().x > 50.0, "{family:?} laid out nothing");
        }
        // egui's fonts stay as fallbacks at the end of every list.
        let defs = definitions();
        let default = FontDefinitions::default();
        for (family, mono) in NAMED.iter().map(|(n, m)| (FontFamily::Name((*n).into()), *m)) {
            let base = &default.families[if mono { &FontFamily::Monospace } else { &FontFamily::Proportional }];
            assert!(defs.families[&family].ends_with(base), "{family:?}");
            assert_eq!(defs.families[&family].len(), base.len() + usize::from(PLEX_BUNDLED));
        }
        assert_eq!(PLEX_BUNDLED, defs.font_data.contains_key("plex-sans-400"));
    }

    #[test]
    fn family_falls_back_without_install() {
        let ctx = egui::Context::default();
        pass(&ctx);
        assert!(!installed(&ctx), "egui's own fonts bind no named family");
        let families = ctx.fonts(|f| f.definitions().families.clone());
        assert!(!families.contains_key(&FontFamily::Name(SANS_600.into())));
        // The two egui families always work.
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            let galley = ctx.fonts_mut(|f| f.layout_no_wrap("abc".into(), FontId::new(14.0, family), Color32::WHITE));
            assert!(galley.size().x > 0.0);
        }
    }

    #[test]
    fn installed_is_false_until_the_next_pass() {
        let ctx = egui::Context::default();
        install(&ctx);
        assert!(!installed(&ctx), "no fonts before the first pass");
        pass(&ctx);
        assert!(installed(&ctx));

        // Installed mid-session: the live fonts change only at the next pass.
        let ctx = egui::Context::default();
        pass(&ctx);
        install(&ctx);
        assert!(!installed(&ctx));
        pass(&ctx);
        assert!(installed(&ctx));
        // Installing again keeps them.
        install(&ctx);
        pass(&ctx);
        assert!(installed(&ctx));
    }

    #[test]
    fn plex_files_match_the_build_script() {
        let script = include_str!("../build.rs");
        for file in PLEX_FILES {
            assert!(script.contains(file), "build.rs does not look for {file}");
        }
        let readme = include_str!("../assets/fonts/README.md");
        for file in PLEX_FILES {
            assert!(readme.contains(file), "the fonts README does not name {file}");
        }
    }
}
