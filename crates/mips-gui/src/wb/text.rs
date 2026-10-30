//! Text roles, labels with painted glyphs and the missing-glyph check (SS §2.2).
//!
//! Sans size = mock px / 12.5 × `Settings.font_size`; mono size = mock px / 13
//! × `Settings.code_font_size`. Stub → KIT: [`font`] returns the closest egui
//! `TextStyle` font, and no tracking, caps or named families are applied yet.

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, Context, FontFamily, FontId, Response, RichText, TextStyle, Ui};
use std::borrow::Cow;

/// Every text role of the design system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    // SS §2.2
    Logo,
    Heading,
    StageTab,
    Button,
    Key,
    Section,
    Body,
    Caption,
    Code,
    Values,
    Status,
    MenuGroup,
    MenuItem,
    MenuSubItem,
    MenuKey,
    DockTab,
    // WN §1.2
    WindowTitle,
    ToolTitle,
    DialogTitle,
    H1,
    H2,
    BodyLarge,
    Mono,
    MonoSmall,
    // WA §1.2
    Eyebrow,
    Body13,
    Micro,
    CodeSmall,
    Stat,
    Title,
    StartTitle,
    /// WA "CardTitle" (Sans 700 15).
    ReportTitle,
    MnemonicXL,
    BasicL,
    HexXL,
    // RC §1, RB §1.2
    SectionSmall,
    CodeHint,
    Display,
    Grid,
    ValuesSmall,
    Console,
    Input,
    /// RB card title (Sans 700 13).
    CardTitle,
    /// RB `Role::Ui` (Sans 12).
    Ui,
    /// RB `Role::Button` (Sans 11.5).
    SmallButton,
}

/// Font weight of a role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
}

/// How a role is set: family, weight, size on the boards, line height, tracking, caps.
#[derive(Clone, Copy, Debug)]
pub struct RoleSpec {
    pub mono: bool,
    pub weight: Weight,
    pub mock_px: f32,
    pub line_height: Option<f32>,
    pub tracking_em: f32,
    pub caps: bool,
}

const fn plain(mono: bool, weight: Weight, mock_px: f32) -> RoleSpec {
    RoleSpec { mono, weight, mock_px, line_height: None, tracking_em: 0.0, caps: false }
}

const fn lined(mono: bool, weight: Weight, mock_px: f32, line_height: f32) -> RoleSpec {
    RoleSpec { mono, weight, mock_px, line_height: Some(line_height), tracking_em: 0.0, caps: false }
}

const fn capital(mono: bool, weight: Weight, mock_px: f32, tracking_em: f32) -> RoleSpec {
    RoleSpec { mono, weight, mock_px, line_height: None, tracking_em, caps: true }
}

/// The spec of a role (board values; KIT refines them).
pub fn spec(role: TypeRole) -> RoleSpec {
    use TypeRole as R;
    use Weight::{Bold, Medium, Regular, SemiBold};
    match role {
        R::Logo => plain(true, SemiBold, 17.0),
        R::Heading => lined(false, SemiBold, 16.0, 22.0),
        R::StageTab => plain(false, SemiBold, 13.0),
        R::Button => plain(false, SemiBold, 12.0),
        R::Key => plain(true, Regular, 12.0),
        R::Section => capital(false, Bold, 12.0, 0.1),
        R::Body => lined(false, Regular, 12.5, 18.0),
        R::Caption => lined(false, Regular, 11.5, 16.0),
        R::Code => lined(true, Regular, 13.0, 25.0),
        R::Values => lined(true, Regular, 12.0, 22.0),
        R::Status => capital(true, Regular, 12.0, 0.0),
        R::MenuGroup => capital(false, Bold, 11.0, 0.1),
        R::MenuItem => plain(false, Regular, 13.5),
        R::MenuSubItem => plain(false, Regular, 12.5),
        R::MenuKey => plain(true, Regular, 11.0),
        R::DockTab => plain(false, SemiBold, 12.0),
        R::WindowTitle => plain(false, SemiBold, 16.0),
        R::ToolTitle => plain(false, SemiBold, 15.0),
        R::DialogTitle => plain(false, SemiBold, 14.0),
        R::H1 => lined(false, Bold, 26.0, 32.0),
        R::H2 => plain(false, Bold, 16.0),
        R::BodyLarge => lined(false, Regular, 14.0, 22.0),
        R::Mono => plain(true, Regular, 12.5),
        R::MonoSmall => plain(true, Regular, 11.5),
        R::Eyebrow => capital(false, Bold, 11.0, 0.08),
        R::Body13 => plain(false, Regular, 13.0),
        R::Micro => plain(false, Regular, 10.5),
        R::CodeSmall => plain(true, Regular, 12.0),
        R::Stat => plain(true, SemiBold, 20.0),
        R::Title => plain(false, Bold, 18.0),
        R::StartTitle => plain(false, Bold, 22.0),
        R::ReportTitle => plain(false, Bold, 15.0),
        R::MnemonicXL => plain(true, Bold, 22.0),
        R::BasicL => plain(true, Medium, 15.0),
        R::HexXL => plain(true, SemiBold, 18.0),
        R::SectionSmall => capital(false, Bold, 10.5, 0.1),
        R::CodeHint => plain(true, Regular, 12.0),
        R::Display => plain(true, Regular, 14.0),
        R::Grid => plain(true, Regular, 12.0),
        R::ValuesSmall => plain(true, Regular, 11.5),
        R::Console => plain(true, Regular, 13.0),
        R::Input => plain(true, Regular, 12.5),
        R::CardTitle => plain(false, Bold, 13.0),
        R::Ui => plain(false, Regular, 12.0),
        R::SmallButton => plain(false, SemiBold, 11.5),
    }
}

/// The font of a role.
pub fn font(ui: &Ui, role: TypeRole) -> FontId {
    font_ctx(ui.ctx(), role)
}

/// [`font`] from a context (its global style).
pub fn font_ctx(ctx: &Context, role: TypeRole) -> FontId {
    // stub → KIT: the closest egui TextStyle font.
    let s = spec(role);
    let style = if s.mono {
        TextStyle::Monospace
    } else if s.mock_px >= 16.0 {
        TextStyle::Heading
    } else if s.mock_px < 11.0 {
        TextStyle::Small
    } else {
        TextStyle::Body
    };
    style.resolve(&ctx.global_style())
}

/// The family for a weight: a named family only when `fonts::installed`.
pub fn family(ctx: &Context, mono: bool, weight: Weight) -> FontFamily {
    // stub → KIT: egui's two families.
    let _ = (ctx, weight);
    if mono { FontFamily::Monospace } else { FontFamily::Proportional }
}

/// Text in a role's font.
pub fn rich(ui: &Ui, role: TypeRole, text: impl Into<String>) -> RichText {
    RichText::new(text.into()).font(font(ui, role))
}

/// A one-run layout job in a role's font and `color`.
pub fn job(ui: &Ui, role: TypeRole, text: &str, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, ui, role, text, color);
    job
}

/// Append a run in a role's font to `job`.
pub fn append(job: &mut LayoutJob, ui: &Ui, role: TypeRole, text: &str, color: Color32) {
    // stub → KIT: tracking, line height and caps.
    job.append(text, 0.0, TextFormat { font_id: font(ui, role), color, ..Default::default() });
}

/// Height of one row of a role.
pub fn row_height(ui: &Ui, role: TypeRole) -> f32 {
    // stub → KIT: the role's line height.
    let font = font(ui, role);
    ui.ctx().fonts_mut(|f| f.row_height(&font))
}

/// The glyph when the active fonts have it, else the ASCII fallback.
pub fn glyph_or<'a>(ctx: &Context, ch: char, ascii: &'a str) -> Cow<'a, str> {
    if missing_glyphs(ctx, &FontFamily::Proportional, &ch.to_string()).is_empty() {
        Cow::Owned(ch.to_string())
    } else {
        Cow::Borrowed(ascii)
    }
}

/// The characters of `text` that `family` cannot draw.
pub fn missing_glyphs(ctx: &Context, family: &FontFamily, text: &str) -> Vec<char> {
    // stub → KIT: reports none.
    let _ = (ctx, family, text);
    Vec::new()
}

/// A label whose glyphs that `icons::glyph_icon` knows are painted as icons.
pub fn label_with_glyphs(ui: &mut Ui, role: TypeRole, text: &str, color: Color32) -> Response {
    // stub → KIT: a plain label.
    let rich = rich(ui, role, text).color(color);
    ui.label(rich)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_resolve_to_fonts() {
        let ctx = Context::default();
        assert_eq!(font_ctx(&ctx, TypeRole::Code).family, FontFamily::Monospace);
        assert_eq!(font_ctx(&ctx, TypeRole::Body).family, FontFamily::Proportional);
        assert!(spec(TypeRole::Section).caps);
        assert_eq!(family(&ctx, true, Weight::Bold), FontFamily::Monospace);
    }
}
