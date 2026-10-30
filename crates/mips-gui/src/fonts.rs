//! The font hook (SS §2.1): named font families for the type roles' weights
//! (IBM Plex Sans / Mono when bundled, else copies of egui's fonts).
//!
//! `install` must run before the first pass (`MipsApp::new`, harness setup):
//! `Context::set_fonts` only takes effect at the next pass, and laying out a
//! `FontFamily::Name` before then panics. `installed` therefore reads the live
//! font definitions, never a marker.

use eframe::egui;

pub const SANS_500: &str = "sans-500";
pub const SANS_600: &str = "sans-600";
pub const SANS_700: &str = "sans-700";
pub const MONO_500: &str = "mono-500";
pub const MONO_600: &str = "mono-600";

/// Whether the IBM Plex fonts are compiled in. Stub → TOKENS (becomes
/// `cfg!(mips_plex_fonts)`, set by `build.rs` when all seven TTFs exist).
pub const PLEX_BUNDLED: bool = false;

/// Register the named families with `ctx.set_fonts`. Stub → TOKENS: does nothing yet.
pub fn install(ctx: &egui::Context) {
    // stub → TOKENS
    let _ = ctx;
}

/// True only when the live font definitions bind every named family.
/// Stub → TOKENS: nothing is installed yet.
pub fn installed(ctx: &egui::Context) -> bool {
    // stub → TOKENS
    let _ = ctx;
    false
}
