//! Readability audit of painted text: contrast and token-placement rules
//! (PLAN §3 C19, D63, SS §1.2).
//!
//! [`audit`] walks a frame's clipped shapes in paint order. It remembers every
//! filled rectangle, circle and ellipse; for each run of text (one colour, one
//! text background) it takes the topmost fill under the run's centre,
//! composites translucent fills and the run's own `TextFormat::background`
//! onto it, and checks:
//!
//! * the contrast floor [`MIN_CONTRAST`] (2.2 : 1) for every run;
//! * the design-system placement rules, by token identity against the active
//!   palette (`ThemeId::from_visuals` of the context's style):
//!   `faint` only on panel or canvas ([`AuditRule::FaintOffPanel`]); in Light,
//!   `label` / `ok` / `warn` never on field ([`AuditRule::LightRoleOnField`]);
//!   in Dark, `error` never on field ([`AuditRule::DarkErrorOnField`]); on
//!   Phosphor's inverted highlight only `#050805` text
//!   ([`AuditRule::PhosphorHighlight`]).
//!
//! Exempt: text in the `disabled` token (and `key_off`, the shortcut text of a
//! disabled button), text painted at reduced opacity (egui's disabled widgets
//! and fades), and text whose centre lies in an [`AuditOptions::dimmed`] rect.
//!
//! The six documented token exceptions of SS §1.2 (faint on raised and on the
//! running line, Light label / ok / warn on field, Dark error on field) are
//! the pairs that miss 4.5 : 1 at the token level. They are all above
//! [`MIN_CONTRAST`], so the contrast check allows them; the placement rules
//! above are what keep them off screen, as the design system requires.

use crate::theme::{self, Palette, ThemeId};
use eframe::egui::{self, Color32, Pos2, Rect, Shape, Vec2, epaint};

/// D63: the contrast floor for every painted text run.
pub const MIN_CONTRAST: f32 = 2.2;

/// What the audit leaves out.
#[derive(Clone, Debug, Default)]
pub struct AuditOptions {
    /// Regions dimmed by design (exempt).
    pub dimmed: Vec<Rect>,
}

/// The rule a problem breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditRule {
    Contrast,
    FaintOffPanel,
    LightRoleOnField,
    DarkErrorOnField,
    PhosphorHighlight,
}

/// A text run that breaks a rule.
#[derive(Clone, Debug)]
pub struct AuditProblem {
    pub rule: AuditRule,
    pub text: String,
    pub rect: Rect,
    pub color: Color32,
    pub fill: Color32,
    pub contrast: f32,
}

/// The area of a filled shape.
#[derive(Clone, Copy, Debug)]
enum Region {
    Rect(Rect),
    Ellipse { center: Pos2, radius: Vec2 },
}

impl Region {
    fn contains(&self, p: Pos2) -> bool {
        match *self {
            Region::Rect(r) => r.contains(p),
            Region::Ellipse { center, radius } => {
                if radius.x <= 0.0 || radius.y <= 0.0 {
                    return false;
                }
                let d = p - center;
                (d.x / radius.x).powi(2) + (d.y / radius.y).powi(2) <= 1.0
            }
        }
    }
}

/// A filled shape painted so far.
#[derive(Clone, Copy, Debug)]
struct Fill {
    region: Region,
    clip: Rect,
    color: Color32,
}

/// One run of a galley: consecutive glyphs of one colour on one text background.
#[derive(Clone, Debug)]
struct Run {
    text: String,
    /// Screen rectangle of the run's glyphs.
    rect: Rect,
    color: Color32,
    background: Color32,
}

/// `fg` (premultiplied, possibly translucent) painted over the opaque `bg`.
fn over(fg: Color32, bg: Color32) -> Color32 {
    let k = 1.0 - f32::from(fg.a()) / 255.0;
    let mix = |f: u8, b: u8| (f32::from(f) + f32::from(b) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
}

/// The colour a glyph is painted in.
fn painted_color(t: &epaint::TextShape, color: Color32) -> Color32 {
    match t.override_text_color {
        Some(c) => c,
        None if color == Color32::PLACEHOLDER => t.fallback_color,
        None => color,
    }
}

/// The runs of a text shape, read from the galley's meshes (so galleys
/// stacked from separately coloured rows keep their colours).
fn runs(t: &epaint::TextShape) -> Vec<Run> {
    let mut runs = Vec::new();
    for placed in &t.galley.rows {
        let offset = t.pos.to_vec2() + placed.pos.to_vec2();
        let visuals = &placed.row.visuals;
        let vertices = &visuals.mesh.vertices;
        // Text backgrounds are quads before the glyph vertices, in row coordinates.
        let backgrounds: Vec<(Rect, Color32)> = vertices
            .get(..visuals.glyph_vertex_range.start)
            .unwrap_or_default()
            .chunks_exact(4)
            .map(|q| (Rect::from_points(&[q[0].pos, q[1].pos, q[2].pos, q[3].pos]), q[0].color))
            .collect();
        let mut current: Option<Run> = None;
        for g in &placed.row.glyphs {
            let v = g.first_vertex as usize;
            if g.uv_rect.is_nothing() || v >= vertices.len() {
                // Spaces have no vertices; they belong to the run they are in.
                if let Some(run) = &mut current {
                    run.text.push(g.chr);
                }
                continue;
            }
            let local = g.logical_rect();
            let background = backgrounds
                .iter()
                .rev()
                .find(|(r, _)| r.contains(local.center()))
                .map_or(Color32::TRANSPARENT, |&(_, c)| c);
            let color = painted_color(t, vertices[v].color);
            let rect = local.translate(offset);
            match &mut current {
                Some(run) if run.color == color && run.background == background => {
                    run.text.push(g.chr);
                    run.rect = run.rect.union(rect);
                }
                _ => {
                    runs.extend(current.take());
                    current = Some(Run { text: g.chr.to_string(), rect, color, background });
                }
            }
        }
        runs.extend(current.take());
    }
    for run in &mut runs {
        run.text = run.text.trim().to_string();
    }
    runs
}

struct Walker<'a> {
    palette: &'a Palette,
    /// What lies under everything (the window's panel fill).
    base: Color32,
    fills: Vec<Fill>,
    opts: &'a AuditOptions,
    problems: Vec<AuditProblem>,
}

impl Walker<'_> {
    fn shape(&mut self, shape: &Shape, clip: Rect) {
        match shape {
            Shape::Vec(shapes) => {
                for s in shapes {
                    self.shape(s, clip);
                }
            }
            Shape::Rect(r) => self.fill(Region::Rect(r.rect), clip, r.fill),
            Shape::Circle(c) => {
                self.fill(Region::Ellipse { center: c.center, radius: Vec2::splat(c.radius) }, clip, c.fill)
            }
            Shape::Ellipse(e) => self.fill(Region::Ellipse { center: e.center, radius: e.radius }, clip, e.fill),
            Shape::Text(t) => self.text(t, clip),
            _ => {}
        }
    }

    fn fill(&mut self, region: Region, clip: Rect, color: Color32) {
        if color.a() > 0 {
            self.fills.push(Fill { region, clip, color });
        }
    }

    /// The colour at `p`: the topmost fill, with translucent fills composited
    /// down to the first opaque one (or the base).
    fn fill_at(&self, p: Pos2) -> Color32 {
        let mut layers = Vec::new();
        for f in self.fills.iter().rev() {
            if f.clip.contains(p) && f.region.contains(p) {
                layers.push(f.color);
                if f.color.a() == u8::MAX {
                    break;
                }
            }
        }
        layers.iter().rev().fold(self.base, |under, &c| over(c, under))
    }

    fn text(&mut self, t: &epaint::TextShape, clip: Rect) {
        let p = self.palette;
        // egui paints disabled widgets (and fades) at reduced opacity: exempt.
        if t.opacity_factor < 1.0 {
            return;
        }
        for run in runs(t) {
            let visible = run.rect.intersect(clip);
            if run.text.is_empty() || !visible.is_positive() {
                continue;
            }
            let at = visible.center();
            if run.color == p.disabled || run.color == p.key_off || self.opts.dimmed.iter().any(|r| r.contains(at)) {
                continue;
            }
            let mut fill = self.fill_at(at);
            if run.background.a() > 0 {
                fill = over(run.background, fill);
            }
            let contrast = theme::contrast(over(run.color, fill), fill);
            let mut problem = |rule| {
                self.problems.push(AuditProblem {
                    rule,
                    text: run.text.clone(),
                    rect: visible,
                    color: run.color,
                    fill,
                    contrast,
                });
            };
            if contrast < MIN_CONTRAST {
                problem(AuditRule::Contrast);
            }
            if run.color == p.faint && fill != p.panel && fill != p.canvas {
                problem(AuditRule::FaintOffPanel);
            }
            match p.id {
                ThemeId::Light if fill == p.field && [p.label, p.ok, p.warn].contains(&run.color) => {
                    problem(AuditRule::LightRoleOnField);
                }
                ThemeId::Dark if fill == p.field && run.color == p.error => problem(AuditRule::DarkErrorOnField),
                ThemeId::Phosphor if fill == p.hi_bg && run.color != p.hi_ink => {
                    problem(AuditRule::PhosphorHighlight);
                }
                _ => {}
            }
        }
    }
}

/// Every problem of the painted text of a frame.
pub fn audit(ctx: &egui::Context, output: &egui::FullOutput, opts: &AuditOptions) -> Vec<AuditProblem> {
    let visuals = ctx.global_style().visuals.clone();
    let mut walker = Walker {
        palette: ThemeId::from_visuals(&visuals).palette(),
        base: visuals.panel_fill,
        fills: Vec::new(),
        opts,
        problems: Vec::new(),
    };
    for clipped in &output.shapes {
        walker.shape(&clipped.shape, clipped.clip_rect);
    }
    walker.problems
}

/// One line describing a problem.
pub fn describe(p: &AuditProblem) -> String {
    format!(
        "{:?}: {:?} ({:?} on {:?}, {:.2} : 1) at {:.0?}",
        p.rule,
        p.text,
        p.color,
        p.fill,
        p.contrast,
        (p.rect.min.x, p.rect.min.y)
    )
}

/// Panic with one line per problem of the frame.
pub fn assert_readable(ctx: &egui::Context, output: &egui::FullOutput) {
    let problems = audit(ctx, output, &AuditOptions::default());
    let lines: Vec<String> = problems.iter().map(describe).collect();
    assert!(lines.is_empty(), "unreadable text:\n{}", lines.join("\n"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{self, StyleKey};
    use crate::settings::ThemeChoice;
    use eframe::egui::text::{LayoutJob, TextFormat};
    use eframe::egui::{FontId, pos2, vec2};
    use epaint::{ClippedShape, TextShape};

    /// A context in a theme, with fonts, after one pass.
    fn ctx_in(theme: ThemeChoice) -> egui::Context {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        ctx
    }

    fn palette(ctx: &egui::Context) -> Palette {
        theme::palette_ctx(ctx)
    }

    fn text_at(ctx: &egui::Context, pos: Pos2, s: &str, color: Color32) -> Shape {
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap(s.to_string(), FontId::proportional(14.0), color));
        Shape::galley(pos, galley, color)
    }

    /// Text at (20, 20), about 30 × 17 points.
    fn text(ctx: &egui::Context, s: &str, color: Color32) -> Shape {
        text_at(ctx, pos2(20.0, 20.0), s, color)
    }

    fn rect(r: Rect, color: Color32) -> Shape {
        Shape::rect_filled(r, 0.0, color)
    }

    fn screen() -> Rect {
        Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))
    }

    fn frame(shapes: Vec<Shape>) -> egui::FullOutput {
        frame_clipped(shapes, screen())
    }

    fn frame_clipped(shapes: Vec<Shape>, clip: Rect) -> egui::FullOutput {
        egui::FullOutput {
            shapes: shapes.into_iter().map(|shape| ClippedShape { clip_rect: clip, shape }).collect(),
            ..Default::default()
        }
    }

    fn rules(ctx: &egui::Context, out: &egui::FullOutput) -> Vec<AuditRule> {
        audit(ctx, out, &AuditOptions::default()).into_iter().map(|p| p.rule).collect()
    }

    #[test]
    fn readable_text_passes_in_every_theme() {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
            let ctx = ctx_in(theme);
            let p = palette(&ctx);
            let out = frame(vec![
                rect(screen(), p.panel),
                text(&ctx, "fact: addi", p.ink),
                text_at(&ctx, pos2(20.0, 60.0), "# comment", p.faint),
                text_at(&ctx, pos2(20.0, 100.0), "muted", p.muted),
            ]);
            assert_eq!(rules(&ctx, &out), [], "{theme:?}");
            assert_readable(&ctx, &out);
        }
    }

    #[test]
    fn low_contrast_is_reported() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        let out = frame(vec![rect(screen(), p.panel), text(&ctx, "pale", Color32::from_gray(235))]);
        let problems = audit(&ctx, &out, &AuditOptions::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        let problem = &problems[0];
        assert_eq!((problem.rule, problem.text.as_str(), problem.fill), (AuditRule::Contrast, "pale", p.panel));
        assert!(problem.contrast < MIN_CONTRAST && problem.rect.width() > 10.0);
        // The Dark palette's PC yellow on a Light panel is the classic mistake.
        let out = frame(vec![rect(screen(), p.panel), text(&ctx, "pc", theme::DARK.status_warn)]);
        assert_eq!(rules(&ctx, &out), [AuditRule::Contrast]);
    }

    #[test]
    fn the_topmost_fill_under_the_text_counts() {
        let ctx = ctx_in(ThemeChoice::Dark);
        let p = palette(&ctx);
        let under = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 40.0));
        // Ink on a light chip painted over the dark panel: unreadable.
        let out = frame(vec![rect(screen(), p.panel), rect(under, p.ink), text(&ctx, "chip", p.ink)]);
        assert_eq!(rules(&ctx, &out), [AuditRule::Contrast]);
        // A chip elsewhere does not matter.
        let away = under.translate(vec2(0.0, 100.0));
        let out = frame(vec![rect(screen(), p.panel), rect(away, p.ink), text(&ctx, "chip", p.ink)]);
        assert_eq!(rules(&ctx, &out), []);
        // A fill painted under the chip but clipped away does not count either.
        let clipped = ClippedShape { clip_rect: away, shape: rect(under, p.ink) };
        let mut out = frame(vec![rect(screen(), p.panel), text(&ctx, "chip", p.ink)]);
        out.shapes.insert(1, clipped);
        assert_eq!(rules(&ctx, &out), []);
        // Circles count as fills (icon discs carry on_accent glyphs).
        let disc = Shape::circle_filled(pos2(35.0, 28.0), 30.0, p.accent);
        let out = frame(vec![rect(screen(), p.panel), disc, text(&ctx, "i", p.on_accent)]);
        assert_eq!(rules(&ctx, &out), []);
    }

    #[test]
    fn translucent_fills_are_composited() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        // A strong translucent ink tint turns the white panel dark, so ink text on it fails.
        let tint = Color32::from_rgba_unmultiplied(16, 35, 63, 230);
        let out = frame(vec![rect(screen(), p.panel), rect(screen(), tint), text(&ctx, "dim", p.ink)]);
        let problems = audit(&ctx, &out, &AuditOptions::default());
        assert_eq!(problems.len(), 1);
        assert_ne!(problems[0].fill, p.panel);
        // A faint tint keeps it readable.
        let tint = Color32::from_rgba_unmultiplied(16, 35, 63, 20);
        let out = frame(vec![rect(screen(), p.panel), rect(screen(), tint), text(&ctx, "ok", p.ink)]);
        assert_eq!(rules(&ctx, &out), []);
        // With nothing painted, the panel fill is under the text.
        let out = frame(vec![text(&ctx, "pale", Color32::from_gray(240))]);
        assert_eq!(audit(&ctx, &out, &AuditOptions::default())[0].fill, p.panel);
    }

    #[test]
    fn disabled_dimmed_faded_and_clipped_text_is_exempt() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        let pale = Color32::from_gray(240);
        // The disabled token (2.34 : 1) and key_off (1.77 : 1) are exempt.
        let out = frame(vec![rect(screen(), p.raised), text(&ctx, "Program finished", p.disabled)]);
        assert_eq!(rules(&ctx, &out), []);
        let out = frame(vec![rect(screen(), p.panel), text(&ctx, "F10", p.key_off)]);
        assert_eq!(rules(&ctx, &out), []);
        // Dimmed regions.
        let out = frame(vec![rect(screen(), p.panel), text(&ctx, "pale", pale)]);
        let dimmed = AuditOptions { dimmed: vec![Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 60.0))] };
        assert!(audit(&ctx, &out, &dimmed).is_empty());
        assert_eq!(rules(&ctx, &out), [AuditRule::Contrast]);
        // Reduced opacity (egui's disabled widgets).
        let galley = ctx.fonts_mut(|f| f.layout_no_wrap("off".into(), FontId::proportional(14.0), pale));
        let mut faded = TextShape::new(pos2(20.0, 20.0), galley, pale);
        faded.opacity_factor = 0.5;
        let out = frame(vec![rect(screen(), p.panel), Shape::Text(faded)]);
        assert_eq!(rules(&ctx, &out), []);
        // Text outside its clip rect is not visible.
        let out = frame_clipped(
            vec![rect(screen(), p.panel), text(&ctx, "pale", pale)],
            Rect::from_min_size(pos2(300.0, 200.0), vec2(50.0, 50.0)),
        );
        assert_eq!(rules(&ctx, &out), []);
    }

    #[test]
    fn faint_is_for_panel_and_canvas_only() {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
            let ctx = ctx_in(theme);
            let p = palette(&ctx);
            for (bg, ok) in [
                (p.panel, true),
                (p.canvas, true),
                (p.raised, false),
                (p.field, false),
                (p.run_bg, false),
                (p.bad_bg, false),
                (p.warn_line_bg, false),
            ] {
                let out = frame(vec![rect(screen(), bg), text(&ctx, "12", p.faint)]);
                let found = rules(&ctx, &out).contains(&AuditRule::FaintOffPanel);
                assert_eq!(found, !ok, "{theme:?}: faint on {bg:?}");
            }
            // Muted is the replacement on raised and tinted rows.
            let out = frame(vec![rect(screen(), p.raised), text(&ctx, "12", p.muted)]);
            assert_eq!(rules(&ctx, &out), []);
        }
    }

    #[test]
    fn light_roles_never_sit_on_field() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        for color in [p.label, p.ok, p.warn] {
            let out = frame(vec![rect(screen(), p.field), text(&ctx, "loop:", color)]);
            assert_eq!(rules(&ctx, &out), [AuditRule::LightRoleOnField], "{color:?}");
            let out = frame(vec![rect(screen(), p.panel), text(&ctx, "loop:", color)]);
            assert_eq!(rules(&ctx, &out), []);
        }
        // In Dark the same roles are fine on field.
        let ctx = ctx_in(ThemeChoice::Dark);
        let p = palette(&ctx);
        for color in [p.label, p.ok, p.warn] {
            let out = frame(vec![rect(screen(), p.field), text(&ctx, "loop:", color)]);
            assert_eq!(rules(&ctx, &out), []);
        }
    }

    #[test]
    fn dark_error_never_sits_on_field() {
        let ctx = ctx_in(ThemeChoice::Dark);
        let p = palette(&ctx);
        let out = frame(vec![rect(screen(), p.field), text(&ctx, "✕ error", p.error)]);
        assert_eq!(rules(&ctx, &out), [AuditRule::DarkErrorOnField]);
        let out = frame(vec![rect(screen(), p.error_bg), text(&ctx, "error", p.error)]);
        assert_eq!(rules(&ctx, &out), []);
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        let out = frame(vec![rect(screen(), p.field), text(&ctx, "error", p.error)]);
        assert_eq!(rules(&ctx, &out), []);
    }

    #[test]
    fn phosphor_highlight_carries_only_black_text() {
        let ctx = ctx_in(ThemeChoice::Phosphor);
        let p = palette(&ctx);
        assert_eq!(p.id, ThemeId::Phosphor);
        let out = frame(vec![rect(screen(), p.cur_bg), text(&ctx, "lw $a0", p.cur_ink.expect("inverted"))]);
        assert_eq!(rules(&ctx, &out), []);
        let out = frame(vec![rect(screen(), p.cur_bg), text(&ctx, "lw", p.syn.ins)]);
        assert_eq!(rules(&ctx, &out), [AuditRule::Contrast, AuditRule::PhosphorHighlight]);
        // Muted green still clears 2.2 on the highlight, but is not allowed there.
        let out = frame(vec![rect(screen(), p.hi_bg), text(&ctx, "# restore", p.faint)]);
        let found = rules(&ctx, &out);
        assert!(
            found.contains(&AuditRule::PhosphorHighlight) && found.contains(&AuditRule::FaintOffPanel),
            "{found:?}"
        );
    }

    #[test]
    fn text_backgrounds_and_runs_are_checked_separately() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        let mut job = LayoutJob::default();
        let font = FontId::monospace(14.0);
        job.append("addi ", 0.0, TextFormat { font_id: font.clone(), color: p.syn.ins, ..Default::default() });
        job.append("$sp", 0.0, TextFormat { font_id: font.clone(), color: p.syn.reg, ..Default::default() });
        job.append(
            " # push",
            0.0,
            TextFormat { font_id: font, color: p.faint, background: p.field, ..Default::default() },
        );
        let galley = ctx.fonts_mut(|f| f.layout_job(job));
        let out = frame(vec![rect(screen(), p.panel), Shape::galley(pos2(20.0, 20.0), galley, p.ink)]);
        let problems = audit(&ctx, &out, &AuditOptions::default());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!((problems[0].rule, problems[0].text.as_str()), (AuditRule::FaintOffPanel, "# push"));
        assert_eq!(problems[0].fill, p.field);
    }

    #[test]
    fn real_frames_are_audited() {
        let ctx = ctx_in(ThemeChoice::Light);
        let p = palette(&ctx);
        let input = || egui::RawInput { screen_rect: Some(screen()), ..Default::default() };
        let mut out = ctx.run_ui(input(), |ui| {
            egui::Frame::new().fill(p.panel).show(ui, |ui| {
                ui.label("Registers");
                ui.colored_label(p.faint, "line 12");
                let _ = ui.button("Step F7");
            });
        });
        out.textures_delta.clear();
        assert_eq!(rules(&ctx, &out), []);
        let mut out = ctx.run_ui(input(), |ui| {
            egui::Frame::new().fill(p.raised).inner_margin(8.0).show(ui, |ui| {
                ui.colored_label(p.faint, "line 12");
            });
        });
        out.textures_delta.clear();
        assert_eq!(rules(&ctx, &out), [AuditRule::FaintOffPanel]);
    }

    #[test]
    #[should_panic(expected = "unreadable text")]
    fn assert_readable_panics_with_the_problems() {
        let ctx = ctx_in(ThemeChoice::Dark);
        let p = palette(&ctx);
        let out = frame(vec![rect(screen(), p.panel), text(&ctx, "invisible", p.panel)]);
        assert_readable(&ctx, &out);
    }
}
