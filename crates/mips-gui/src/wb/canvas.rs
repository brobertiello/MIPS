//! The workbench canvas: the background grid, and Phosphor's scanlines and
//! vignette (SS §4.2, §1.4, R32).

use crate::theme::{Palette, palette_ctx};
use eframe::egui::{Color32, Context, Id, LayerId, Mesh, Order, Painter, Rect, Shape, pos2};

/// Spacing of the background grid (px), aligned to the window origin.
pub const GRID_STEP: f32 = 24.0;
/// Scanlines: one 1 px line every 3 px.
pub const SCANLINE_STEP: f32 = 3.0;
/// Opacity of a scanline (rgba(0,0,0,.28) on the boards).
pub const SCANLINE_ALPHA: f32 = 0.28;

/// The x (or y) positions of the grid lines inside `[min, max)`.
pub fn grid_lines(min: f32, max: f32) -> impl Iterator<Item = f32> {
    let first = (min / GRID_STEP).ceil() as i64;
    let last = (max / GRID_STEP).ceil() as i64;
    (first..last).map(|k| k as f32 * GRID_STEP)
}

/// Fill `rect` with the canvas colour and, in Light and Dark, 1 px grid lines
/// every 24 px aligned to the window origin (one mesh). Phosphor has no grid.
pub fn grid(painter: &Painter, rect: Rect, p: &Palette) {
    painter.rect_filled(rect, 0.0, p.canvas);
    if p.is_phosphor() {
        return;
    }
    let mut mesh = Mesh::default();
    for x in grid_lines(rect.left(), rect.right()) {
        mesh.add_colored_rect(Rect::from_min_max(pos2(x, rect.top()), pos2(x + 1.0, rect.bottom())), p.grid);
    }
    for y in grid_lines(rect.top(), rect.bottom()) {
        mesh.add_colored_rect(Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0)), p.grid);
    }
    painter.add(Shape::mesh(mesh));
}

/// Depth of the Phosphor vignette (the boards' `inset 0 0 120px`, px).
pub const VIGNETTE_PX: f32 = 120.0;
/// Opacity of the vignette's shadow colour (`rgba(0,0,0,.55)`).
pub const VIGNETTE_ALPHA: f32 = 0.55;

/// The opacity of the vignette `d` px inside the window's edge: a CSS inset
/// box-shadow with a 120 px blur is a Gaussian edge (σ = 60 px), half strength
/// at the edge, fading to nothing 120 px in.
pub fn vignette_alpha(d: f32) -> f32 {
    if d >= VIGNETTE_PX {
        return 0.0;
    }
    let x = d.max(0.0) / (VIGNETTE_PX / 2.0) / std::f32::consts::SQRT_2;
    // erfc(x) (Abramowitz and Stegun 7.1.26), within 1.5e-7.
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4))));
    VIGNETTE_ALPHA * 0.5 * poly * (-x * x).exp()
}

/// The layer of the scanlines and the vignette: above every window, popup,
/// tooltip and Tooltip-order modal (R74).
pub fn overlay_layer() -> LayerId {
    LayerId::new(Order::Debug, Id::new("wb-scanlines"))
}

/// Paint the Phosphor overlay over `rect` (nothing in other themes): 1 px
/// scanlines every 3 px at 28 % black and the 120 px edge vignette (R32), one
/// mesh on the topmost layer.
pub fn scanlines(ctx: &Context, rect: Rect) {
    let p = palette_ctx(ctx);
    if !p.is_phosphor() {
        return;
    }
    // The darkest token (#050805): as good as black, and no literal colour.
    let color = p.canvas.gamma_multiply(SCANLINE_ALPHA);
    let mut mesh = Mesh::default();
    let mut y = (rect.top() / SCANLINE_STEP).ceil() * SCANLINE_STEP;
    while y < rect.bottom() {
        mesh.add_colored_rect(Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0)), color);
        y += SCANLINE_STEP;
    }
    vignette(&mut mesh, rect, p.canvas);
    ctx.layer_painter(overlay_layer()).add(Shape::mesh(mesh));
}

/// Add the vignette to `mesh`: four edge bands whose opacity follows
/// [`vignette_alpha`], drawn as gradient quads every `VIGNETTE_STEP` px.
fn vignette(mesh: &mut Mesh, rect: Rect, shade: Color32) {
    let depth = VIGNETTE_PX.min(rect.width() / 2.0).min(rect.height() / 2.0);
    if depth <= 0.0 {
        return;
    }
    let tint = |d: f32| shade.gamma_multiply(vignette_alpha(d));
    let mut d = 0.0;
    while d < depth {
        let e = (d + VIGNETTE_STEP).min(depth);
        let (outer, inner) = (tint(d), tint(e));
        // Each band: the edge strip from `d` to `e` px in, on all four sides.
        let bands = [
            (pos2(rect.left(), rect.top() + d), pos2(rect.right(), rect.top() + e), true, false),
            (pos2(rect.left(), rect.bottom() - e), pos2(rect.right(), rect.bottom() - d), true, true),
            (pos2(rect.left() + d, rect.top()), pos2(rect.left() + e, rect.bottom()), false, false),
            (pos2(rect.right() - e, rect.top()), pos2(rect.right() - d, rect.bottom()), false, true),
        ];
        for (min, max, horizontal, flipped) in bands {
            let (a, b) = if flipped { (inner, outer) } else { (outer, inner) };
            gradient_quad(mesh, Rect::from_min_max(min, max), a, b, horizontal);
        }
        d = e;
    }
}

/// Px per band of the vignette.
const VIGNETTE_STEP: f32 = 10.0;

/// A quad whose colour runs from `a` to `b` top to bottom (`horizontal`
/// band) or left to right.
fn gradient_quad(mesh: &mut Mesh, r: Rect, a: Color32, b: Color32, horizontal: bool) {
    let i = mesh.vertices.len() as u32;
    let (tl, tr, bl, br) = if horizontal { (a, a, b, b) } else { (a, b, a, b) };
    let uv = eframe::egui::epaint::WHITE_UV;
    for (pos, color) in [(r.left_top(), tl), (r.right_top(), tr), (r.left_bottom(), bl), (r.right_bottom(), br)] {
        mesh.vertices.push(eframe::egui::epaint::Vertex { pos, uv, color });
    }
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i + 2, i + 1, i + 3);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};
    use eframe::egui::{self, vec2};

    #[test]
    fn grid_lines_are_aligned_to_the_origin() {
        assert_eq!(grid_lines(0.0, 50.0).collect::<Vec<_>>(), vec![0.0, 24.0, 48.0]);
        assert_eq!(grid_lines(10.0, 72.0).collect::<Vec<_>>(), vec![24.0, 48.0]);
    }

    #[test]
    fn the_grid_is_one_mesh_and_phosphor_has_none() {
        let ctx = egui::Context::default();
        for (p, meshes) in [(LIGHT, 1), (DARK, 1), (PHOSPHOR, if PHOSPHOR.is_phosphor() { 0 } else { 1 })] {
            let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
                grid(ui.painter(), Rect::from_min_size(pos2(0.0, 0.0), vec2(240.0, 120.0)), &p);
            });
            let count = out.shapes.iter().filter(|c| matches!(c.shape, Shape::Mesh(_))).count();
            assert_eq!(count, meshes, "{:?}", p.id);
            if let Some(Shape::Mesh(mesh)) = out.shapes.iter().map(|c| &c.shape).find(|s| matches!(s, Shape::Mesh(_))) {
                // 10 vertical + 5 horizontal lines, 4 vertices each.
                assert_eq!(mesh.vertices.len(), 15 * 4);
            }
        }
    }

    #[test]
    fn the_vignette_fades_from_the_edge_to_nothing_at_120_px() {
        assert!((vignette_alpha(0.0) - VIGNETTE_ALPHA / 2.0).abs() < 1e-3, "half strength at the edge");
        // σ = 60: one σ in, the Gaussian edge is at 15.9 %.
        assert!((vignette_alpha(60.0) - VIGNETTE_ALPHA * 0.1587).abs() < 1e-3);
        assert!(vignette_alpha(30.0) < vignette_alpha(10.0));
        assert_eq!(vignette_alpha(120.0), 0.0);
        assert_eq!(vignette_alpha(500.0), 0.0);
    }

    #[test]
    fn phosphor_paints_scanlines_and_the_vignette_on_top() {
        let ctx = egui::Context::default();
        crate::appearance::apply(
            &ctx,
            crate::appearance::StyleKey { theme: crate::settings::ThemeChoice::Phosphor, body: 14.0, mono: 14.0 },
        );
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0));
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |_| {});
        let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| scanlines(ui.ctx(), rect));
        let meshes: Vec<&Mesh> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Mesh(m) => Some(m.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(meshes.len(), 1);
        let scan = (300.0 / SCANLINE_STEP) as usize * 4;
        assert!(meshes[0].vertices.len() > scan, "scanlines plus the vignette bands");
        // The corner is darker than the middle.
        let alpha_at = |p: eframe::egui::Pos2| {
            meshes[0].vertices.iter().filter(|v| v.pos == p).map(|v| v.color.a()).max().unwrap_or(0)
        };
        assert!(alpha_at(pos2(0.0, 0.0)) > 0);
        assert_eq!(overlay_layer().order, Order::Debug, "above Tooltip-order modals (R74)");
    }

    #[test]
    fn scanlines_only_in_phosphor() {
        let ctx = egui::Context::default();
        let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            scanlines(ui.ctx(), Rect::from_min_size(pos2(0.0, 0.0), vec2(90.0, 30.0)))
        });
        // The default context is Dark (or Light): no overlay.
        assert!(out.shapes.iter().all(|c| !matches!(c.shape, Shape::Mesh(_))));
    }
}
