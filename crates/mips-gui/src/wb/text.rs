//! Text roles, labels with painted glyphs and the missing-glyph check (SS §2.2).
//!
//! Every role is a ratio of the user's text sizes: sans size = board px / 12.5
//! × the Body size, mono size = board px / 13 × the Monospace size (the sizes
//! `appearance::apply` installs from `Settings.font_size` and
//! `Settings.code_font_size`). Line heights and letter spacing scale with the
//! size, and caps roles are upper-cased. In Phosphor every sans role uses the
//! mono family of the same weight. Weights 500–700 use the named families of
//! `fonts` once `fonts::installed` sees them bound; until then (and without the
//! Plex files) every weight uses egui's two families.
//!
//! egui's default fonts lack many symbols (▾ ▸ ● ✕ ✓ ▶ ❚ …, SS §2.1). Text that
//! contains them goes through [`label_with_glyphs`] or [`layout_glyphs`], which
//! reserve room for each such glyph and paint it with [`super::icons`].

use super::icons::{self, Icon};
use crate::fonts;
use crate::theme::ThemeId;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    Color32, Context, FontFamily, FontId, Galley, Painter, Pos2, Rect, Response, RichText, Sense, Style, TextStyle,
    TextWrapMode, Ui, Vec2, pos2, vec2,
};
use std::borrow::Cow;
use std::sync::Arc;

/// The board's body size (px) that `Settings.font_size` stands for.
pub const MOCK_BODY_PX: f32 = 12.5;
/// The board's code size (px) that `Settings.code_font_size` stands for.
pub const MOCK_CODE_PX: f32 = 13.0;

/// Every text role of the design system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    // SS §2.2
    Logo,
    #[cfg(test)]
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

impl TypeRole {
    /// Every role, in declaration order.
    #[cfg(test)]
    pub const ALL: [TypeRole; 45] = {
        use TypeRole::*;
        [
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
            WindowTitle,
            ToolTitle,
            DialogTitle,
            H1,
            H2,
            BodyLarge,
            Mono,
            MonoSmall,
            Eyebrow,
            Body13,
            Micro,
            CodeSmall,
            Stat,
            Title,
            StartTitle,
            ReportTitle,
            MnemonicXL,
            BasicL,
            HexXL,
            SectionSmall,
            CodeHint,
            Display,
            Grid,
            ValuesSmall,
            Console,
            Input,
            CardTitle,
            Ui,
            SmallButton,
        ]
    };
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

/// The spec of a role: the board values of SS §2.2, WN §1.2, WA §1.2, RC §1 and RB §1.2.
pub fn spec(role: TypeRole) -> RoleSpec {
    use TypeRole as R;
    use Weight::{Bold, Regular, SemiBold};
    match role {
        R::Logo => plain(true, SemiBold, 17.0),
        #[cfg(test)]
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
        R::Eyebrow => capital(false, SemiBold, 11.0, 0.08),
        R::Body13 => lined(false, Regular, 13.0, 19.0),
        R::Micro => plain(false, Regular, 11.0),
        R::CodeSmall => lined(true, Regular, 12.5, 21.0),
        R::Stat => plain(true, SemiBold, 20.0),
        R::Title => plain(false, Bold, 20.0),
        R::StartTitle => plain(false, Bold, 22.0),
        R::ReportTitle => plain(false, Bold, 15.0),
        R::MnemonicXL => plain(true, Bold, 20.0),
        R::BasicL => plain(true, Bold, 18.0),
        R::HexXL => RoleSpec { tracking_em: 0.04, ..plain(true, Regular, 22.0) },
        // RC §1: 12 px (BITMAP DISPLAY, KEYBOARD & DISPLAY); the 11 px DECODE /
        // ASSEMBLE labels of the Inspector use Eyebrow-size text.
        R::SectionSmall => capital(false, Bold, 12.0, 0.08),
        R::CodeHint => plain(true, Regular, 12.0),
        R::Display => plain(true, SemiBold, 18.0),
        R::Grid => plain(true, SemiBold, 10.5),
        R::ValuesSmall => lined(true, Regular, 11.5, 21.0),
        R::Console => lined(true, Regular, 12.5, 19.0),
        R::Input => plain(true, Regular, 13.0),
        R::CardTitle => plain(false, Bold, 13.0),
        R::Ui => plain(false, Regular, 12.0),
        R::SmallButton => plain(false, Regular, 11.5),
    }
}

/// Body and Monospace sizes of a style (points).
fn sizes(style: &Style) -> (f32, f32) {
    (TextStyle::Body.resolve(style).size, TextStyle::Monospace.resolve(style).size)
}

/// Points per board px for a sans (`false`) or mono (`true`) role in `style`.
pub fn scale(style: &Style, mono: bool) -> f32 {
    let (body, code) = sizes(style);
    if mono { code / MOCK_CODE_PX } else { body / MOCK_BODY_PX }
}

fn font_in(ctx: &Context, style: &Style, role: TypeRole, weight: Weight) -> FontId {
    let s = spec(role);
    let size = s.mock_px * scale(style, s.mono);
    let mono = s.mono || ThemeId::from_visuals(&style.visuals) == ThemeId::Phosphor;
    FontId::new(size, family(ctx, mono, weight))
}

/// The font of a role (the ui's text sizes and theme).
pub fn font(ui: &Ui, role: TypeRole) -> FontId {
    font_in(ui.ctx(), ui.style(), role, spec(role).weight)
}

/// [`font`] from a context (its global style).
pub fn font_ctx(ctx: &Context, role: TypeRole) -> FontId {
    font_in(ctx, &ctx.global_style(), role, spec(role).weight)
}

/// The font of a role set in another weight (e.g. a bold lead-in in a Body notice).
pub fn font_weighted(ui: &Ui, role: TypeRole, weight: Weight) -> FontId {
    font_in(ui.ctx(), ui.style(), role, weight)
}

/// The named family of a weight, or `None` for regular text (egui's own families).
pub fn named_family(mono: bool, weight: Weight) -> Option<&'static str> {
    match (mono, weight) {
        (_, Weight::Regular) => None,
        (false, Weight::Medium) => Some(fonts::SANS_500),
        (false, Weight::SemiBold) => Some(fonts::SANS_600),
        (false, Weight::Bold) => Some(fonts::SANS_700),
        (true, Weight::Medium) => Some(fonts::MONO_500),
        // Plex Mono comes in 400, 500 and 600 (SS §2.1): 700 uses 600.
        (true, Weight::SemiBold | Weight::Bold) => Some(fonts::MONO_600),
    }
}

/// egui's own family for sans or mono text.
fn base_family(mono: bool) -> FontFamily {
    if mono { FontFamily::Monospace } else { FontFamily::Proportional }
}

/// The family for a weight: a named family only when `fonts::installed`.
pub fn family(ctx: &Context, mono: bool, weight: Weight) -> FontFamily {
    match named_family(mono, weight) {
        Some(name) if fonts::installed(ctx) => FontFamily::Name(name.into()),
        _ => base_family(mono),
    }
}

/// The text a role shows (upper-cased for caps roles).
fn cased(role: TypeRole, text: &str) -> Cow<'_, str> {
    if spec(role).caps { Cow::Owned(text.to_uppercase()) } else { Cow::Borrowed(text) }
}

/// The text format of a role: font, tracking, line height and `color`.
pub fn format(ui: &Ui, role: TypeRole, color: Color32) -> TextFormat {
    format_with(font(ui, role), role, color)
}

/// [`format`] with the role's font replaced by `font` (same tracking and line
/// height ratios, scaled to `font`'s size).
pub fn format_with(font: FontId, role: TypeRole, color: Color32) -> TextFormat {
    let s = spec(role);
    let k = font.size / s.mock_px;
    TextFormat {
        extra_letter_spacing: s.tracking_em * font.size,
        line_height: s.line_height.map(|h| h * k),
        font_id: font,
        color,
        ..Default::default()
    }
}

/// Text in a role's font, tracking, line height and case.
pub fn rich(ui: &Ui, role: TypeRole, text: impl Into<String>) -> RichText {
    let s = spec(role);
    let font = font(ui, role);
    let text: String = text.into();
    let text = if s.caps { text.to_uppercase() } else { text };
    let k = font.size / s.mock_px;
    RichText::new(text)
        .extra_letter_spacing(s.tracking_em * font.size)
        .line_height(s.line_height.map(|h| h * k))
        .font(font)
}

/// A one-run layout job in a role's font and `color`.
pub fn job(ui: &Ui, role: TypeRole, text: &str, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    append(&mut job, ui, role, text, color);
    job
}

/// Append a run in a role's font (tracking, line height, caps) to `job`.
pub fn append(job: &mut LayoutJob, ui: &Ui, role: TypeRole, text: &str, color: Color32) {
    job.append(&cased(role, text), 0.0, format(ui, role, color));
}

/// Height of one row of a role: its line height, or the font's row height.
pub fn row_height(ui: &Ui, role: TypeRole) -> f32 {
    let s = spec(role);
    let font = font(ui, role);
    match s.line_height {
        Some(h) => h * font.size / s.mock_px,
        None => ui.ctx().fonts_mut(|f| f.row_height(&font)),
    }
}

/// The glyph when the active fonts have it, else the ASCII fallback.
pub fn glyph_or<'a>(ctx: &Context, ch: char, ascii: &'a str) -> Cow<'a, str> {
    if missing_glyphs(ctx, &FontFamily::Proportional, &ch.to_string()).is_empty() {
        Cow::Owned(ch.to_string())
    } else {
        Cow::Borrowed(ascii)
    }
}

/// `family` if the live fonts bind it, else egui's family of the same kind
/// (a named family that is not bound yet would panic when used).
fn bound_family(ctx: &Context, family: &FontFamily) -> FontFamily {
    match family {
        FontFamily::Name(name) => {
            if ctx.fonts(|f| f.definitions().families.contains_key(family)) {
                family.clone()
            } else {
                base_family(name.starts_with("mono"))
            }
        }
        other => other.clone(),
    }
}

/// The characters of `text` that `family` cannot draw, each once, in order.
/// Whitespace and control characters never count as missing. Needs a context
/// that has run at least one pass (egui has no fonts before that).
pub fn missing_glyphs(ctx: &Context, family: &FontFamily, text: &str) -> Vec<char> {
    let font = FontId::new(14.0, bound_family(ctx, family));
    let mut missing = Vec::new();
    ctx.fonts_mut(|f| {
        let mut replacement = None;
        for c in text.chars() {
            if c.is_whitespace() || c.is_control() || missing.contains(&c) {
                continue;
            }
            if lacks_glyph(f, &font, c, &mut replacement) {
                missing.push(c);
            }
        }
    });
    missing
}

/// The atlas cell of `font`'s replacement glyph, once looked up.
type Replacement = Option<Option<[[u16; 2]; 2]>>;

/// Whether `font` draws `c` as its replacement glyph. egui 0.36's `has_glyph`
/// also answers false for every char of the face that holds the replacement
/// glyph (◻); for Monospace that is Hack, so even "a" and "·" would count.
fn lacks_glyph(
    f: &mut eframe::egui::epaint::text::FontsView<'_>,
    font: &FontId,
    c: char,
    replacement: &mut Replacement,
) -> bool {
    if f.has_glyph(font, c) {
        return false;
    }
    let uv = glyph_uv(f, font, c);
    uv == *replacement.get_or_insert_with(|| glyph_uv(f, font, '◻'))
}

/// The atlas cell (min, max) a lone `c` is drawn from in `font`.
fn glyph_uv(f: &mut eframe::egui::epaint::text::FontsView<'_>, font: &FontId, c: char) -> Option<[[u16; 2]; 2]> {
    let galley = f.layout_no_wrap(c.to_string(), font.clone(), Color32::PLACEHOLDER);
    galley.rows.first().and_then(|row| row.glyphs.first()).map(|glyph| [glyph.uv_rect.min, glyph.uv_rect.max])
}

/// Room a painted glyph takes in running text and the size of its icon, both
/// in em of the surrounding font.
fn glyph_metrics(icon: Icon) -> (f32, f32) {
    match icon {
        Icon::Dot => (0.62, 0.44),
        // The boards' ▲: 0.75 em wide, 0.67 em tall.
        Icon::Triangle | Icon::TriangleDown => (0.92, 0.74),
        Icon::Ring | Icon::HalfDot | Icon::QuarterDot => (0.78, 0.6),
        Icon::CaretDown | Icon::CaretUp | Icon::CaretRight | Icon::CaretLeft => (0.62, 0.52),
        Icon::Ellipsis => (1.0, 0.82),
        Icon::Pause => (0.66, 0.6),
        // ◀ and ▶ in button labels: 0.6 × 0.67 em as on the header boards,
        // in the same room as before (the header's width budget, R26).
        Icon::Back | Icon::Play => (0.8, 0.7),
        // ↺ in "↺ write back $a0 ← 2": about 9 px at 12.5 px text (R49).
        Icon::UndoRound => (0.86, 0.74),
        // ⇧ in shortcut text (`Ctrl+⇧+S`): a cap-high arrow in a narrow slot.
        Icon::Shift => (0.66, 0.72),
        Icon::Expand | Icon::Gear | Icon::Warn | Icon::Hourglass => (0.86, 0.72),
        Icon::ArrowRight | Icon::ArrowLeft | Icon::ArrowUp | Icon::ArrowDown => (0.9, 0.7),
        _ => (0.8, 0.62),
    }
}

/// Text laid out with room for its painted glyphs, and the icons to paint there.
#[derive(Clone)]
pub struct GlyphText {
    pub galley: Arc<Galley>,
    /// Each painted glyph: its rect relative to the galley's origin, the icon
    /// and its colour (`Color32::PLACEHOLDER` takes the paint colour).
    pub icons: Vec<(Rect, Icon, Color32)>,
}

impl GlyphText {
    /// The size of the laid-out text.
    pub fn size(&self) -> Vec2 {
        self.galley.size()
    }

    /// Paint the text and its icons with the galley's origin at `pos`;
    /// `color` replaces `Color32::PLACEHOLDER` in both.
    pub fn paint(&self, painter: &Painter, pos: Pos2, color: Color32) {
        painter.galley(pos, self.galley.clone(), color);
        for &(rect, icon, c) in &self.icons {
            let c = if c == Color32::PLACEHOLDER { color } else { c };
            icons::paint(painter, rect.translate(pos.to_vec2()), icon, c);
        }
    }
}

/// A placeholder in a job: the char index of its space, the icon, its colour,
/// the font size and the slot width.
struct Mark {
    index: usize,
    icon: Icon,
    color: Color32,
    size: f32,
    slot: f32,
}

/// How one char of a run is laid out.
#[derive(Clone, Copy, PartialEq)]
enum CharKind {
    /// In the run's font.
    Plain,
    /// Missing from the run's font but in egui's proportional fonts: set in
    /// the proportional family at the same size.
    Fallback,
    /// Painted as an icon.
    Icon(Icon),
}

/// The kind of every char of `text` in `format`'s font.
fn char_kinds(ctx: &Context, text: &str, format: &TextFormat) -> Vec<CharKind> {
    let check = format.font_id.family != FontFamily::Proportional && !text.is_ascii();
    let fallback = FontId::new(format.font_id.size, FontFamily::Proportional);
    let mut kinds: Vec<CharKind> =
        text.chars().map(|c| icons::glyph_icon(c).map_or(CharKind::Plain, CharKind::Icon)).collect();
    if check {
        ctx.fonts_mut(|f| {
            let (mut own, mut other) = (None, None);
            for (kind, c) in kinds.iter_mut().zip(text.chars()) {
                if *kind == CharKind::Plain
                    && !c.is_ascii()
                    && !c.is_whitespace()
                    && lacks_glyph(f, &format.font_id, c, &mut own)
                    && !lacks_glyph(f, &fallback, c, &mut other)
                {
                    *kind = CharKind::Fallback;
                }
            }
        });
    }
    kinds
}

/// Lay out `runs` (text, format), leaving a slot for every char that
/// [`icons::glyph_icon`] knows and recording the icon to paint there. The
/// slot is a space whose leading space widens it to the icon's room. Chars
/// the run's font lacks but egui's proportional font has are set in that
/// font (see `CharKind::Fallback`).
pub fn layout_glyphs(ctx: &Context, runs: &[(&str, TextFormat)], wrap: TextWrapping) -> GlyphText {
    let mut job = LayoutJob { wrap, ..Default::default() };
    let mut marks = Vec::new();
    let mut chars = 0usize;
    for (text, format) in runs {
        let kinds = char_kinds(ctx, text, format);
        let space_w = if kinds.iter().any(|k| matches!(k, CharKind::Icon(_))) {
            let font = format.font_id.clone();
            ctx.fonts_mut(|f| f.glyph_width(&font, ' '))
        } else {
            0.0
        };
        let fallback_format =
            TextFormat { font_id: FontId::new(format.font_id.size, FontFamily::Proportional), ..format.clone() };
        let mut pending = String::new();
        let mut pending_kind = CharKind::Plain;
        let flush = |job: &mut LayoutJob, pending: &mut String, kind: CharKind, chars: &mut usize| {
            if pending.is_empty() {
                return;
            }
            *chars += pending.chars().count();
            let fmt = if kind == CharKind::Fallback { fallback_format.clone() } else { format.clone() };
            job.append(pending, 0.0, fmt);
            pending.clear();
        };
        for (c, kind) in text.chars().zip(kinds) {
            match kind {
                CharKind::Icon(icon) => {
                    flush(&mut job, &mut pending, pending_kind, &mut chars);
                    let size = format.font_id.size;
                    let slot = glyph_metrics(icon).0 * size;
                    let leading = (slot - space_w).max(0.0);
                    marks.push(Mark { index: chars, icon, color: format.color, size, slot: leading + space_w });
                    job.append(" ", leading, format.clone());
                    chars += 1;
                }
                kind => {
                    if kind != pending_kind {
                        flush(&mut job, &mut pending, pending_kind, &mut chars);
                        pending_kind = kind;
                    }
                    pending.push(c);
                }
            }
        }
        flush(&mut job, &mut pending, pending_kind, &mut chars);
    }
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    let icons = place_marks(&galley, &marks);
    GlyphText { galley, icons }
}

/// Find each mark's space in the laid-out rows and give its icon a rect.
fn place_marks(galley: &Galley, marks: &[Mark]) -> Vec<(Rect, Icon, Color32)> {
    let mut out = Vec::new();
    if marks.is_empty() {
        return out;
    }
    let mut index = 0usize;
    let mut next = 0usize;
    for placed in &galley.rows {
        for glyph in &placed.row.glyphs {
            while next < marks.len() && marks[next].index < index {
                next += 1; // elided
            }
            if let Some(mark) = marks.get(next).filter(|m| m.index == index && glyph.chr == ' ') {
                let right = placed.pos.x + glyph.pos.x + glyph.advance_width;
                let left = right - mark.slot;
                let baseline = placed.pos.y + glyph.pos.y;
                let center = pos2((left + right) / 2.0, baseline - 0.34 * mark.size);
                let side = glyph_metrics(mark.icon).1 * mark.size;
                out.push((Rect::from_center_size(center, vec2(side, side)), mark.icon, mark.color));
                next += 1;
            }
            index += 1;
        }
        if placed.ends_with_newline {
            index += 1;
        }
    }
    out
}

/// One role's run laid out with its glyphs painted (see [`layout_glyphs`]).
pub fn glyph_text(ui: &Ui, role: TypeRole, text: &str, color: Color32, wrap: TextWrapping) -> GlyphText {
    let text = cased(role, text);
    layout_glyphs(ui.ctx(), &[(&text, format(ui, role, color))], wrap)
}

/// The wrapping a label uses in `ui` (its wrap mode over the available width).
pub fn ui_wrapping(ui: &Ui) -> TextWrapping {
    let width = ui.available_width();
    match ui.wrap_mode() {
        TextWrapMode::Extend => TextWrapping::no_max_width(),
        TextWrapMode::Wrap => TextWrapping::wrap_at_width(width),
        TextWrapMode::Truncate => TextWrapping::truncate_at_width(width),
    }
}

/// A label whose glyphs that `icons::glyph_icon` knows are painted as icons
/// ("Run ▸ (F5)", "⋯ 16,380 words…", "✔ program finished"): the one way to
/// put such glyphs inside running text.
pub fn label_with_glyphs(ui: &mut Ui, role: TypeRole, text: &str, color: Color32) -> Response {
    let text_owned = text.to_owned();
    let laid = glyph_text(ui, role, text, color, ui_wrapping(ui));
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), color);
    }
    response.widget_info(|| eframe::egui::WidgetInfo::labeled(eframe::egui::WidgetType::Label, true, &text_owned));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{self, StyleKey};
    use crate::settings::ThemeChoice;
    use eframe::egui::RawInput;

    /// A context that has run one pass with the app's text sizes (body, code).
    fn ctx_with(body: f32, code: f32) -> Context {
        let ctx = Context::default();
        appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body, mono: code });
        let _ = crate::wb::tests::run(&ctx, RawInput::default(), |_| {});
        ctx
    }

    #[test]
    fn roles_resolve_to_fonts() {
        let ctx = ctx_with(14.0, 14.0);
        assert_eq!(font_ctx(&ctx, TypeRole::Code).family, FontFamily::Monospace);
        assert_eq!(font_ctx(&ctx, TypeRole::Body).family, FontFamily::Proportional);
        assert!(spec(TypeRole::Section).caps);
        // The named families are not bound in a context without the font hook.
        assert_eq!(family(&ctx, true, Weight::Bold), FontFamily::Monospace);
        assert_eq!(family(&ctx, false, Weight::SemiBold), FontFamily::Proportional);
    }

    #[test]
    fn role_sizes_follow_the_text_sizes() {
        let ctx = ctx_with(14.0, 13.0);
        // Body = 12.5 board px = the Body size; Code = 13 board px = the Monospace size.
        assert_eq!(font_ctx(&ctx, TypeRole::Body).size, 14.0);
        assert_eq!(font_ctx(&ctx, TypeRole::Code).size, 13.0);
        assert!((font_ctx(&ctx, TypeRole::Heading).size - 16.0 / 12.5 * 14.0).abs() < 1e-4);
        assert!((font_ctx(&ctx, TypeRole::Logo).size - 17.0).abs() < 1e-4);
        let big = ctx_with(20.0, 26.0);
        assert!((font_ctx(&big, TypeRole::Caption).size - 11.5 / 12.5 * 20.0).abs() < 1e-4);
        assert!((font_ctx(&big, TypeRole::Values).size - 24.0).abs() < 1e-4);
    }

    #[test]
    fn weights_map_to_the_named_families() {
        assert_eq!(named_family(false, Weight::Regular), None);
        assert_eq!(named_family(true, Weight::Regular), None);
        assert_eq!(named_family(false, Weight::Medium), Some(fonts::SANS_500));
        assert_eq!(named_family(false, Weight::SemiBold), Some(fonts::SANS_600));
        assert_eq!(named_family(false, Weight::Bold), Some(fonts::SANS_700));
        assert_eq!(named_family(true, Weight::Medium), Some(fonts::MONO_500));
        assert_eq!(named_family(true, Weight::SemiBold), Some(fonts::MONO_600));
        assert_eq!(named_family(true, Weight::Bold), Some(fonts::MONO_600));
    }

    #[test]
    fn formats_carry_tracking_line_height_and_caps() {
        let ctx = ctx_with(14.0, 14.0);
        let _ = crate::wb::tests::run(&ctx, RawInput::default(), |ui| {
            let section = format(ui, TypeRole::Section, Color32::PLACEHOLDER);
            assert!((section.extra_letter_spacing - 0.1 * section.font_id.size).abs() < 1e-4);
            assert_eq!(section.line_height, None);
            let body = format(ui, TypeRole::Body, Color32::PLACEHOLDER);
            assert!((body.line_height.unwrap() - 18.0 / 12.5 * 14.0).abs() < 1e-4);
            assert!((row_height(ui, TypeRole::Code) - 25.0 / 13.0 * 14.0).abs() < 1e-4);
            let j = job(ui, TypeRole::Section, "code · history", Color32::PLACEHOLDER);
            assert_eq!(j.text, "CODE · HISTORY");
            assert_eq!(rich(ui, TypeRole::MenuGroup, "file").text(), "FILE");
            assert_eq!(rich(ui, TypeRole::Body, "file").text(), "file");
        });
    }

    #[test]
    fn every_role_has_a_sane_spec() {
        for role in TypeRole::ALL {
            let s = spec(role);
            assert!((9.0..=28.0).contains(&s.mock_px), "{role:?} size {}", s.mock_px);
            if let Some(h) = s.line_height {
                assert!(h >= s.mock_px, "{role:?} line height {h} below its size");
            }
            assert!(s.tracking_em >= 0.0 && s.tracking_em <= 0.12, "{role:?}");
        }
    }

    #[test]
    fn phosphor_sets_sans_roles_in_mono() {
        let ctx = ctx_with(14.0, 14.0);
        let mut style = (*ctx.global_style()).clone();
        // The Phosphor style is recognised by its panel colour (ThemeId::from_visuals).
        style.visuals.dark_mode = true;
        style.visuals.panel_fill = crate::theme::PHOSPHOR.panel;
        let phosphor = ThemeId::from_visuals(&style.visuals) == ThemeId::Phosphor;
        let body = font_in(&ctx, &style, TypeRole::Body, Weight::Regular);
        assert_eq!(body.family == FontFamily::Monospace, phosphor);
        assert_eq!(font_in(&ctx, &style, TypeRole::Code, Weight::Regular).family, FontFamily::Monospace);
    }

    #[test]
    fn missing_glyphs_lists_each_missing_char_once() {
        let ctx = ctx_with(14.0, 14.0);
        let missing = missing_glyphs(&ctx, &FontFamily::Proportional, "a ▸ b ▸ ✕\n·");
        assert!(missing.contains(&'▸'), "{missing:?}");
        assert_eq!(missing.iter().filter(|&&c| c == '▸').count(), 1);
        assert!(!missing.contains(&'a') && !missing.contains(&' ') && !missing.contains(&'\n'));
        assert!(!missing.contains(&'·'), "the middle dot is in egui's fonts");
        // egui's has_glyph says no for every char of Hack (the Monospace face
        // holding ◻); the chars it really draws are not missing.
        assert_eq!(missing_glyphs(&ctx, &FontFamily::Monospace, "abc ·"), Vec::<char>::new());
        // A named family that is not bound falls back instead of panicking.
        let named = FontFamily::Name(fonts::SANS_600.into());
        assert!(missing_glyphs(&ctx, &named, "abc").is_empty());
        assert_eq!(glyph_or(&ctx, '▸', ">"), ">");
        assert_eq!(glyph_or(&ctx, '·', "."), "·");
    }

    #[test]
    fn label_with_glyphs_paints_known_glyphs() {
        let ctx = ctx_with(14.0, 14.0);
        let mut laid = None;
        let out = crate::wb::tests::run(&ctx, RawInput::default(), |ui| {
            laid = Some(glyph_text(
                ui,
                TypeRole::Body,
                "Run ▸ (F5) ✔ done",
                Color32::PLACEHOLDER,
                TextWrapping::no_max_width(),
            ));
            let color = ui.visuals().text_color();
            label_with_glyphs(ui, TypeRole::Body, "⋯ 16,380 words…", color);
        });
        let laid = laid.unwrap();
        let painted: Vec<Icon> = laid.icons.iter().map(|&(_, icon, _)| icon).collect();
        assert_eq!(painted, vec![Icon::CaretRight, Icon::CheckRound]);
        // The glyphs themselves never reach the galley; each slot is a space.
        assert!(!laid.galley.text().contains('▸') && !laid.galley.text().contains('✔'));
        // The icons sit between the words, in order, inside the text's height.
        let (first, second) = (laid.icons[0].0, laid.icons[1].0);
        assert!(first.right() < second.left());
        assert!(first.top() >= 0.0 && first.bottom() <= laid.size().y + 0.5);
        // The label painted its text once and the ⋯ as the three dots of Icon::Ellipsis.
        let count = |f: fn(&eframe::egui::Shape) -> bool| out.shapes.iter().filter(|c| f(&c.shape)).count();
        assert_eq!(count(|s| matches!(s, eframe::egui::Shape::Text(_))), 1);
        assert_eq!(count(|s| matches!(s, eframe::egui::Shape::Circle(_))), 3);
    }

    #[test]
    fn mono_runs_borrow_missing_punctuation_from_the_proportional_font() {
        let ctx = ctx_with(14.0, 14.0);
        let _ = crate::wb::tests::run(&ctx, RawInput::default(), |ui| {
            let laid = glyph_text(
                ui,
                TypeRole::Values,
                "fact ran 78× · ok",
                Color32::PLACEHOLDER,
                TextWrapping::no_max_width(),
            );
            let families: Vec<FontFamily> =
                laid.galley.job.sections.iter().map(|s| s.format.font_id.family.clone()).collect();
            let missing = missing_glyphs(ui.ctx(), &FontFamily::Monospace, "×·");
            if missing.is_empty() {
                assert!(families.iter().all(|f| *f == FontFamily::Monospace));
            } else {
                assert!(families.contains(&FontFamily::Proportional), "{families:?}");
                assert_eq!(laid.galley.text(), "fact ran 78× · ok");
            }
        });
    }

    #[test]
    fn glyph_slots_survive_wrapping() {
        let ctx = ctx_with(14.0, 14.0);
        let _ = crate::wb::tests::run(&ctx, RawInput::default(), |ui| {
            let text = "one ▸ two ▸ three ▸ four ▸ five ▸ six ▸ seven ▸ eight";
            let laid = glyph_text(ui, TypeRole::Body, text, Color32::PLACEHOLDER, TextWrapping::wrap_at_width(80.0));
            assert!(laid.galley.rows.len() > 1);
            assert_eq!(laid.icons.len(), 7);
            let truncated =
                glyph_text(ui, TypeRole::Body, text, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(80.0));
            assert!(truncated.icons.len() < 7);
        });
    }
}
