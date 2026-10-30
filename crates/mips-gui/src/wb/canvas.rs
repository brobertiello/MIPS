//! The workbench canvas: the background grid and Phosphor's scanlines (SS §4.2, §1.4).

use crate::theme::{Palette, palette_ctx};
use eframe::egui::{Context, Id, LayerId, Mesh, Order, Painter, Rect, Shape, pos2};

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

/// Paint the Phosphor scanline overlay over `rect` (nothing in other themes):
/// 1 px lines every 3 px at 28 % black, one mesh on the foreground layer.
pub fn scanlines(ctx: &Context, rect: Rect) {
    let p = palette_ctx(ctx);
    if !p.is_phosphor() {
        return;
    }
    // The darkest token (#050805) at 28 %: as good as black, and no literal colour.
    let color = p.canvas.gamma_multiply(SCANLINE_ALPHA);
    let mut mesh = Mesh::default();
    let mut y = (rect.top() / SCANLINE_STEP).ceil() * SCANLINE_STEP;
    while y < rect.bottom() {
        mesh.add_colored_rect(Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + 1.0)), color);
        y += SCANLINE_STEP;
    }
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("wb-scanlines")));
    painter.add(Shape::mesh(mesh));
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
    fn scanlines_only_in_phosphor() {
        let ctx = egui::Context::default();
        let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            scanlines(ui.ctx(), Rect::from_min_size(pos2(0.0, 0.0), vec2(90.0, 30.0)))
        });
        // The default context is Dark (or Light): no overlay.
        assert!(out.shapes.iter().all(|c| !matches!(c.shape, Shape::Mesh(_))));
    }
}
