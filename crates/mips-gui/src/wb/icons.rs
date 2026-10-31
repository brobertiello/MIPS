//! Painted icons for the glyphs egui's default fonts lack (SS §3.2, WN §1.3).
//!
//! Every icon is a small vector drawing (convex polygons, circles and 1.5–2 px
//! strokes) sized to the square centred in the rect it is given: about 10 px
//! for text-height icons, 16 px for the header gear. [`glyph_icon`] maps the
//! characters the specs use to icons, so text can carry them
//! (`wb::text::label_with_glyphs`).

#[cfg(test)]
use super::TypeRole;
use eframe::egui::epaint::PathShape;
use eframe::egui::{Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Every painted icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    CaretDown,
    CaretUp,
    CaretRight,
    CaretLeft,
    ChevronLeft,
    ChevronRight,
    Back,
    Play,
    Pause,
    Stop,
    Dot,
    Ring,
    HalfDot,
    QuarterDot,
    Triangle,
    TriangleDown,
    Cross,
    Check,
    CheckRound,
    Box,
    BoxChecked,
    Bolt,
    StepOver,
    StepOut,
    Refresh,
    Undo,
    Redo,
    Expand,
    ArrowRight,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    Return,
    Gear,
    Info,
    Warn,
    Question,
    Hourglass,
    Pencil,
    Diamond,
    DiamondOutline,
    Square,
    Function,
    Search,
    Ellipsis,
    /// ★ (added by KIT: C5 lists ★ among the glyphs `glyph_icon` covers).
    Star,
    /// ↺: the round counter-clockwise arrow with its head on top (the Undo
    /// disc of WinToasts, the write-back bracket of the Machine tab; R49).
    UndoRound,
    /// ⇧: the Shift key arrow (R60).
    Shift,
}

impl Icon {
    /// Every icon, in declaration order.
    #[cfg(test)]
    pub const ALL: [Icon; 48] = {
        use Icon::*;
        [
            CaretDown,
            CaretUp,
            CaretRight,
            CaretLeft,
            ChevronLeft,
            ChevronRight,
            Back,
            Play,
            Pause,
            Stop,
            Dot,
            Ring,
            HalfDot,
            QuarterDot,
            Triangle,
            TriangleDown,
            Cross,
            Check,
            CheckRound,
            Box,
            BoxChecked,
            Bolt,
            StepOver,
            StepOut,
            Refresh,
            Undo,
            Redo,
            Expand,
            ArrowRight,
            ArrowLeft,
            ArrowUp,
            ArrowDown,
            Return,
            Gear,
            Info,
            Warn,
            Question,
            Hourglass,
            Pencil,
            Diamond,
            DiamondOutline,
            Square,
            Function,
            Search,
            Ellipsis,
            Star,
            UndoRound,
            Shift,
        ]
    };
}

/// Draws in a unit square mapped onto the icon's square.
struct Pen<'a> {
    painter: &'a Painter,
    origin: Pos2,
    side: f32,
    color: Color32,
    width: f32,
}

impl Pen<'_> {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        pos2(self.origin.x + x * self.side, self.origin.y + y * self.side)
    }

    fn pts(&self, pts: &[(f32, f32)]) -> Vec<Pos2> {
        pts.iter().map(|&(x, y)| self.p(x, y)).collect()
    }

    fn stroke(&self) -> Stroke {
        Stroke::new(self.width, self.color)
    }

    /// An open polyline.
    fn line(&self, pts: &[(f32, f32)]) {
        self.painter.add(Shape::line(self.pts(pts), self.stroke()));
    }

    /// A closed outline.
    fn outline(&self, pts: &[(f32, f32)]) {
        self.painter.add(Shape::Path(PathShape::closed_line(self.pts(pts), self.stroke())));
    }

    /// A filled convex polygon.
    fn fill(&self, pts: &[(f32, f32)]) {
        self.painter.add(Shape::convex_polygon(self.pts(pts), self.color, Stroke::NONE));
    }

    fn fill_points(&self, pts: Vec<Pos2>) {
        self.painter.add(Shape::convex_polygon(pts, self.color, Stroke::NONE));
    }

    fn rect(&self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.painter.rect_filled(Rect::from_min_max(self.p(x0, y0), self.p(x1, y1)), 0.0, self.color);
    }

    fn disc(&self, x: f32, y: f32, r: f32) {
        self.painter.circle_filled(self.p(x, y), r * self.side, self.color);
    }

    fn ring(&self, x: f32, y: f32, r: f32) {
        self.painter.circle_stroke(self.p(x, y), r * self.side - self.width / 2.0, self.stroke());
    }

    /// Points on an arc (angles in radians, screen orientation: 0 = right, π/2 = down).
    fn arc(&self, cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Vec<Pos2> {
        let steps = ((to - from).abs() / (PI / 12.0)).ceil().max(2.0) as usize;
        (0..=steps)
            .map(|i| {
                let a = from + (to - from) * i as f32 / steps as f32;
                self.p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect()
    }

    fn arc_line(&self, cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Vec<Pos2> {
        let pts = self.arc(cx, cy, r, from, to);
        self.painter.add(Shape::line(pts.clone(), self.stroke()));
        pts
    }

    /// A filled arrowhead with its tip at `tip`, pointing along `dir` (screen units).
    fn head(&self, tip: Pos2, dir: Vec2, len: f32) {
        let d = dir.normalized();
        let n = vec2(-d.y, d.x);
        let l = len * self.side;
        let base = tip - d * l;
        self.fill_points(vec![tip, base + n * (l * 0.62), base - n * (l * 0.62)]);
    }

    /// An arc ending in an arrowhead at `to`.
    fn arc_arrow(&self, cx: f32, cy: f32, r: f32, from: f32, to: f32) {
        // Stop the stroke short of the tip so the head stays sharp.
        let head = 0.3;
        let travel = if to >= from { 1.0 } else { -1.0 };
        let shorten = head * 0.7 / r * travel;
        let pts = self.arc_line(cx, cy, r, from, to - shorten);
        let tip = self.p(cx + r * to.cos(), cy + r * to.sin());
        let last = *pts.last().unwrap_or(&tip);
        let dir = if (tip - last).length() > 0.01 { tip - last } else { vec2(1.0, 0.0) };
        self.head(tip, dir, head);
    }
}

/// Paint `icon` sized to `rect` (the largest centred square).
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    if side <= 0.0 {
        return;
    }
    let square = Rect::from_center_size(rect.center(), vec2(side, side));
    let width = if icon == Icon::Gear { (side * 2.0 / 24.0).max(1.0) } else { (side * 0.15).clamp(1.0, 2.0) };
    let pen = Pen { painter, origin: square.min, side, color, width };
    draw(&pen, icon);
}

fn draw(pen: &Pen<'_>, icon: Icon) {
    match icon {
        Icon::CaretDown => pen.fill(&[(0.1, 0.3), (0.9, 0.3), (0.5, 0.78)]),
        Icon::CaretUp => pen.fill(&[(0.1, 0.72), (0.5, 0.24), (0.9, 0.72)]),
        Icon::CaretRight => pen.fill(&[(0.28, 0.1), (0.76, 0.5), (0.28, 0.9)]),
        Icon::CaretLeft => pen.fill(&[(0.72, 0.1), (0.72, 0.9), (0.24, 0.5)]),
        Icon::ChevronLeft => pen.line(&[(0.66, 0.14), (0.3, 0.5), (0.66, 0.86)]),
        Icon::ChevronRight => pen.line(&[(0.34, 0.14), (0.7, 0.5), (0.34, 0.86)]),
        // The boards' ◀ ("◀ Back F8"): 8 × 9 px at 12 px text, Play mirrored.
        Icon::Back => pen.fill(&[(0.92, 0.04), (0.92, 0.96), (0.06, 0.5)]),
        // WbRunRunning's ▶: about 9 × 10 px in a 10 px square.
        Icon::Play => pen.fill(&[(0.08, 0.04), (0.94, 0.5), (0.08, 0.96)]),
        Icon::Pause => {
            pen.rect(0.18, 0.1, 0.4, 0.9);
            pen.rect(0.6, 0.1, 0.82, 0.9);
        }
        Icon::Stop => pen.rect(0.12, 0.12, 0.88, 0.88),
        Icon::Square => pen.rect(0.2, 0.2, 0.8, 0.8),
        Icon::Dot => pen.disc(0.5, 0.5, 0.46),
        Icon::Ring => pen.ring(0.5, 0.5, 0.46),
        Icon::HalfDot => {
            pen.ring(0.5, 0.5, 0.46);
            let mut pts = pen.arc(0.5, 0.5, 0.46, FRAC_PI_2, 3.0 * FRAC_PI_2);
            pts.push(pen.p(0.5, 0.5));
            pen.fill_points(pts);
        }
        Icon::QuarterDot => {
            pen.ring(0.5, 0.5, 0.46);
            let mut pts = pen.arc(0.5, 0.5, 0.46, -FRAC_PI_2, 0.0);
            pts.push(pen.p(0.5, 0.5));
            pen.fill_points(pts);
        }
        // The boards' ▲ ("Stack ▲"): 9 px wide, 8 px tall at 12 px text.
        Icon::Triangle => pen.fill(&[(0.5, 0.06), (1.0, 0.94), (0.0, 0.94)]),
        Icon::TriangleDown => pen.fill(&[(0.06, 0.12), (0.94, 0.12), (0.5, 0.9)]),
        Icon::Cross => {
            pen.line(&[(0.16, 0.16), (0.84, 0.84)]);
            pen.line(&[(0.84, 0.16), (0.16, 0.84)]);
        }
        Icon::Check => pen.line(&[(0.12, 0.52), (0.4, 0.8), (0.88, 0.22)]),
        Icon::CheckRound => {
            let heavy = Pen { width: pen.width * 1.45, ..*pen };
            heavy.line(&[(0.12, 0.5), (0.4, 0.8), (0.9, 0.2)]);
        }
        Icon::Box => pen.outline(&[(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9)]),
        Icon::BoxChecked => {
            pen.outline(&[(0.1, 0.1), (0.9, 0.1), (0.9, 0.9), (0.1, 0.9)]);
            pen.line(&[(0.26, 0.52), (0.44, 0.7), (0.76, 0.32)]);
        }
        Icon::Bolt => {
            pen.fill(&[(0.64, 0.02), (0.18, 0.58), (0.56, 0.58)]);
            pen.fill(&[(0.44, 0.42), (0.82, 0.42), (0.36, 0.98)]);
        }
        Icon::StepOver => {
            // The boards' ⮩ (WbRunStepOver): a short drop on the left, then a
            // heavy bar to the right ending in an arrowhead.
            let heavy = Pen { width: (pen.width * 1.4).min(pen.side * 0.22), ..*pen };
            heavy.line(&[(0.12, 0.3), (0.12, 0.62), (0.66, 0.62)]);
            pen.head(pen.p(0.96, 0.62), vec2(1.0, 0.0), 0.36);
        }
        Icon::StepOut => {
            // Up out of the call and back to the caller.
            pen.line(&[(0.72, 0.92), (0.72, 0.52)]);
            pen.arc_arrow(0.47, 0.52, 0.25, 0.0, -PI);
        }
        Icon::Refresh => pen.arc_arrow(0.5, 0.52, 0.34, -1.2, -1.2 + 1.7 * PI),
        Icon::Undo => pen.arc_arrow(0.55, 0.62, 0.32, 0.0, -PI),
        // ↺: Refresh mirrored, counter-clockwise with the head on top.
        Icon::UndoRound => pen.arc_arrow(0.5, 0.54, 0.38, PI + 1.2, PI + 1.2 - 1.7 * PI),
        Icon::Redo => pen.arc_arrow(0.45, 0.62, 0.32, PI, 2.0 * PI),
        Icon::Expand => {
            pen.line(&[(0.26, 0.74), (0.74, 0.26)]);
            pen.head(pen.p(0.9, 0.1), vec2(1.0, -1.0), 0.34);
            pen.head(pen.p(0.1, 0.9), vec2(-1.0, 1.0), 0.34);
        }
        Icon::ArrowRight => arrow(pen, (0.08, 0.5), (0.92, 0.5)),
        Icon::ArrowLeft => arrow(pen, (0.92, 0.5), (0.08, 0.5)),
        Icon::ArrowUp => arrow(pen, (0.5, 0.92), (0.5, 0.08)),
        Icon::ArrowDown => arrow(pen, (0.5, 0.08), (0.5, 0.92)),
        Icon::Return => {
            pen.line(&[(0.86, 0.14), (0.86, 0.6), (0.34, 0.6)]);
            pen.head(pen.p(0.08, 0.6), vec2(-1.0, 0.0), 0.32);
        }
        Icon::Gear => {
            // The board's sun-like gear: a circle (r 3 of 24) and 8 rays from 7 to 10.
            pen.ring(0.5, 0.5, 4.0 / 24.0);
            for k in 0..8 {
                let a = k as f32 * TAU / 8.0;
                let (c, s) = (a.cos(), a.sin());
                pen.line(&[
                    (0.5 + c * 7.0 / 24.0, 0.5 + s * 7.0 / 24.0),
                    (0.5 + c * 10.5 / 24.0, 0.5 + s * 10.5 / 24.0),
                ]);
            }
        }
        Icon::Info => {
            pen.ring(0.5, 0.5, 0.48);
            mark(pen, Icon::Info);
        }
        Icon::Warn => {
            pen.outline(&[(0.5, 0.08), (0.95, 0.9), (0.05, 0.9)]);
            let inner = Pen { origin: pen.p(0.18, 0.24), side: pen.side * 0.64, ..*pen };
            mark(&inner, Icon::Warn);
        }
        Icon::Question => {
            pen.ring(0.5, 0.5, 0.48);
            mark(pen, Icon::Question);
        }
        Icon::Hourglass => {
            pen.line(&[(0.2, 0.08), (0.8, 0.08)]);
            pen.line(&[(0.2, 0.92), (0.8, 0.92)]);
            pen.outline(&[(0.28, 0.1), (0.72, 0.1), (0.28, 0.9), (0.72, 0.9)]);
            pen.fill(&[(0.5, 0.62), (0.68, 0.88), (0.32, 0.88)]);
        }
        Icon::Pencil => {
            pen.fill(&[(0.66, 0.1), (0.9, 0.34), (0.4, 0.84), (0.16, 0.6)]);
            pen.fill(&[(0.14, 0.64), (0.36, 0.86), (0.06, 0.94)]);
        }
        Icon::Diamond => pen.fill(&[(0.5, 0.06), (0.94, 0.5), (0.5, 0.94), (0.06, 0.5)]),
        Icon::DiamondOutline => pen.outline(&[(0.5, 0.08), (0.92, 0.5), (0.5, 0.92), (0.08, 0.5)]),
        Icon::Function => {
            pen.line(&[(0.8, 0.16), (0.68, 0.08), (0.56, 0.12), (0.5, 0.3), (0.44, 0.8), (0.36, 0.92), (0.2, 0.88)]);
            pen.line(&[(0.3, 0.42), (0.72, 0.42)]);
        }
        Icon::Search => {
            pen.ring(0.42, 0.42, 0.3);
            let heavy = Pen { width: pen.width * 1.3, ..*pen };
            heavy.line(&[(0.64, 0.64), (0.92, 0.92)]);
        }
        Icon::Ellipsis => {
            for x in [0.16, 0.5, 0.84] {
                pen.disc(x, 0.55, 0.09);
            }
        }
        Icon::Shift => {
            // ⇧: an outlined arrow pointing up.
            // Narrower than tall, as the boards' Plex ⇧ in `Ctrl+⇧+S` (R89).
            pen.outline(&[
                (0.5, 0.04),
                (0.88, 0.46),
                (0.67, 0.46),
                (0.67, 0.94),
                (0.33, 0.94),
                (0.33, 0.46),
                (0.12, 0.46),
            ]);
        }
        Icon::Star => {
            let (cx, cy, outer, inner) = (0.5, 0.54, 0.48, 0.2);
            let point = |k: usize, r: f32| {
                let a = -FRAC_PI_2 + k as f32 * TAU / 10.0;
                pen.p(cx + r * a.cos(), cy + r * a.sin())
            };
            pen.fill_points((0..5).map(|k| point(2 * k + 1, inner)).collect());
            for k in 0..5 {
                pen.fill_points(vec![
                    point(2 * k, outer),
                    point((2 * k + 1) % 10, inner),
                    point((2 * k + 9) % 10, inner),
                ]);
            }
        }
    }
}

/// A straight arrow from `from` to its head at `to`: a thin shaft and a small
/// head, as the boards' → in running text and on the data path.
fn arrow(pen: &Pen<'_>, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (pen.p(from.0, from.1), pen.p(to.0, to.1));
    let dir = b - a;
    let stop = b - dir.normalized() * (0.24 * pen.side);
    let thin = Stroke::new((pen.width * 0.8).max(1.0), pen.color);
    pen.painter.add(Shape::line_segment([a, stop], thin));
    pen.head(b, dir, 0.32);
}

/// The inner mark of the round icons: i, ! or ?.
fn mark(pen: &Pen<'_>, icon: Icon) {
    match icon {
        Icon::Info => {
            pen.disc(0.5, 0.29, 0.075);
            pen.line(&[(0.5, 0.44), (0.5, 0.76)]);
        }
        Icon::Warn => {
            pen.line(&[(0.5, 0.22), (0.5, 0.58)]);
            pen.disc(0.5, 0.76, 0.075);
        }
        Icon::Question => {
            let pts = pen.arc(0.5, 0.38, 0.15, -PI, 0.55);
            let mut line = pts;
            line.push(pen.p(0.5, 0.6));
            pen.painter.add(Shape::line(line, pen.stroke()));
            pen.disc(0.5, 0.76, 0.07);
        }
        other => draw(pen, other),
    }
}

/// Paint only the inner mark of `icon` (Info → i, Warn → !, Question → ?;
/// every other icon as [`paint`]) for icons on a filled shape (discs, the
/// 18 px squares of notice strips).
pub fn paint_mark(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    if side <= 0.0 {
        return;
    }
    let square = Rect::from_center_size(rect.center(), vec2(side, side));
    let width = (side * 0.16).clamp(1.0, 2.2);
    mark(&Pen { painter, origin: square.min, side, color, width }, icon);
}

/// A filled disc with an icon's mark on it (toast and status icons).
pub fn disc(painter: &Painter, center: Pos2, radius: f32, bg: Color32, icon: Icon, fg: Color32) {
    painter.circle_filled(center, radius, bg);
    let side = radius * 1.15;
    paint_mark(painter, Rect::from_center_size(center, vec2(side, side)), icon, fg);
}

/// An icon of `size` points placed like a glyph in the layout.
pub fn inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, icon, color);
    }
    response
}

/// An icon followed by a label in a role's font.
#[cfg(test)]
pub fn icon_label(ui: &mut Ui, icon: Icon, text: &str, role: TypeRole, color: Color32) -> Response {
    let size = super::text::font(ui, role).size * 0.72;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = size * 0.45;
        inline(ui, icon, size, color);
        super::text::label_with_glyphs(ui, role, text, color);
    })
    .response
}

/// The icon painted in place of a glyph inside running text.
pub fn glyph_icon(ch: char) -> Option<Icon> {
    Some(match ch {
        '▾' => Icon::CaretDown,
        '▴' => Icon::CaretUp,
        '▸' => Icon::CaretRight,
        '◂' => Icon::CaretLeft,
        '●' => Icon::Dot,
        '○' => Icon::Ring,
        '◐' => Icon::HalfDot,
        '◔' => Icon::QuarterDot,
        '▲' => Icon::Triangle,
        '▼' => Icon::TriangleDown,
        '✕' | '✖' => Icon::Cross,
        '✓' => Icon::Check,
        '✔' => Icon::CheckRound,
        '☐' => Icon::Box,
        '☑' => Icon::BoxChecked,
        '◀' => Icon::Back,
        '▶' => Icon::Play,
        '❚' => Icon::Pause,
        '⤢' => Icon::Expand,
        '→' => Icon::ArrowRight,
        '←' => Icon::ArrowLeft,
        '↑' => Icon::ArrowUp,
        '↓' => Icon::ArrowDown,
        '↵' => Icon::Return,
        '⮩' => Icon::StepOver,
        '⮪' => Icon::StepOut,
        '↶' => Icon::Undo,
        '↺' => Icon::UndoRound,
        '⇧' => Icon::Shift,
        '↻' => Icon::Refresh,
        '↷' => Icon::Redo,
        '⚡' => Icon::Bolt,
        '⚙' => Icon::Gear,
        '⚠' => Icon::Warn,
        'ⓘ' => Icon::Info,
        '⏳' => Icon::Hourglass,
        '✎' => Icon::Pencil,
        '◆' => Icon::Diamond,
        '◇' => Icon::DiamondOutline,
        '■' => Icon::Square,
        'ƒ' => Icon::Function,
        '⌕' => Icon::Search,
        '⋯' => Icon::Ellipsis,
        '★' => Icon::Star,
        _ => return None,
    })
}
