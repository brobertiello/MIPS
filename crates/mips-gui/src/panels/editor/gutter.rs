//! The editor's gutter (WA §3.3.5): an 18 px marker column and the line
//! numbers, painted over the left edge of the code viewport so they stay put
//! while the text scrolls sideways.
//!
//! Each row shows at most one marker, by priority: breakpoint ● (`bp`, a
//! disabled one as a `bp_off` ring) > PC arrow (`cur_bar`) > error ✕
//! (`error`) > warning ▲ (`warn`) > the hover ghost ● (`bp_ghost`, only on
//! lines that can hold a breakpoint). Every marker is painted, never typed.
//! Numbers are right-aligned with 14 px of padding: `faint` on plain rows,
//! `muted` on tinted rows, `ink` 600 on the caret row; from 1,000 lines on
//! they are grouped ("1,184") and the column widens from 32 to 50 px.

use super::{DiagMark, Markers};
use crate::run_loop::group_thousands;
use crate::theme::Palette;
use crate::wb::{Icon, icons, metrics};
use eframe::egui::{self, Color32, Painter, Pos2, Rect, RichText, Shape, Stroke, pos2, vec2};
use mips_core::Severity;

/// Board px of the marker column.
pub const MARKER_PX: f32 = 18.0;
/// Board px of the number column up to 999 lines.
pub const NUMBERS_PX: f32 = 32.0;
/// Board px of the number column from 1,000 lines on.
pub const WIDE_NUMBERS_PX: f32 = 50.0;
/// Board px between a number and the code.
pub const NUMBER_PAD_PX: f32 = 14.0;
/// Lines from which numbers are grouped and the column is wide.
pub const WIDE_FROM: usize = 1_000;

/// Horizontal layout of the gutter, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// The marker column.
    pub marker_w: f32,
    /// The number column and its padding (0 when numbers are hidden).
    pub numbers_w: f32,
    /// Space between a number's right edge and the code.
    pub pad: f32,
    /// The whole gutter.
    pub width: f32,
}

impl Geometry {
    /// The gutter of a document with `lines` lines in code of `scale` points
    /// per board px (`code size / 13`), whose widest digit is `digit_w`
    /// wide: the marker column, then the numbers (32 or 50 px, wider only
    /// when the numbers need it) and their 14 px of padding.
    pub fn new(lines: usize, show_numbers: bool, scale: f32, digit_w: f32) -> Self {
        let marker_w = MARKER_PX * scale;
        let pad = NUMBER_PAD_PX * scale;
        let numbers_w = if show_numbers {
            let px = if lines >= WIDE_FROM { WIDE_NUMBERS_PX } else { NUMBERS_PX };
            let widest = number_text(lines.max(1) as u32, lines).chars().count() as f32 * digit_w;
            (px * scale).max(widest).ceil() + pad
        } else {
            0.0
        };
        Self { marker_w, numbers_w, pad, width: marker_w + numbers_w }
    }

    /// Where the number of a row ends (it is right-aligned there).
    pub fn number_right(&self, left: f32) -> f32 {
        left + self.width - self.pad
    }

    /// The centre of a row's marker.
    pub fn marker_center(&self, left: f32, y_mid: f32) -> Pos2 {
        pos2(left + self.marker_w / 2.0, y_mid)
    }
}

/// The text of a line number: grouped ("1,184") in documents of 1,000
/// lines or more.
pub fn number_text(line: u32, lines: usize) -> String {
    if lines >= WIDE_FROM { group_thousands(u64::from(line)) } else { line.to_string() }
}

/// The marker a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Breakpoint,
    DisabledBreakpoint,
    Pc,
    Error,
    Warning,
    /// The breakpoint preview while the pointer is on a breakable row.
    Ghost,
}

/// The one marker of a row, by priority: a breakpoint (`Some(true)`
/// enabled, `Some(false)` disabled) > the PC > an error > a warning > the
/// hover ghost.
pub fn mark(breakpoint: Option<bool>, pc: bool, worst: Option<Severity>, ghost: bool) -> Option<Mark> {
    match (breakpoint, pc, worst) {
        (Some(true), ..) => Some(Mark::Breakpoint),
        (Some(false), ..) => Some(Mark::DisabledBreakpoint),
        (None, true, _) => Some(Mark::Pc),
        (None, false, Some(Severity::Error)) => Some(Mark::Error),
        (None, false, Some(Severity::Warning)) => Some(Mark::Warning),
        (None, false, None) => ghost.then_some(Mark::Ghost),
    }
}

/// The marker of 1-based `line` this frame.
pub(super) fn mark_of(markers: &Markers, line: u32, hovered: bool) -> Option<Mark> {
    let breakpoint = if markers.disabled.contains(&line) {
        Some(false)
    } else {
        markers.breakpoints.contains(&line).then_some(true)
    };
    let breakable = markers.code_lines.as_ref().is_none_or(|l| l.contains(&line));
    mark(breakpoint, markers.pc_line == Some(line), markers.worst(line), hovered && breakable)
}

/// Paint a marker centred at `center`; `s` is points per board px.
pub fn paint_mark(painter: &Painter, center: Pos2, mark: Mark, s: f32, p: &Palette) {
    let dot = 5.0 * s;
    match mark {
        Mark::Breakpoint => {
            painter.circle_filled(center, dot, p.bp);
        }
        Mark::DisabledBreakpoint => {
            painter.circle_stroke(center, dot - 0.75 * s, Stroke::new(1.5 * s, p.bp_off));
        }
        Mark::Ghost => {
            painter.circle_filled(center, dot, p.bp_ghost);
        }
        Mark::Pc => {
            let r = 5.0 * s;
            let points = vec![
                pos2(center.x - r * 0.8, center.y - r),
                pos2(center.x + r, center.y),
                pos2(center.x - r * 0.8, center.y + r),
            ];
            painter.add(Shape::convex_polygon(points, p.cur_bar, Stroke::NONE));
        }
        Mark::Error => icons::paint(painter, Rect::from_center_size(center, vec2(8.0, 8.0) * s), Icon::Cross, p.error),
        Mark::Warning => {
            icons::paint(painter, Rect::from_center_size(center, vec2(8.0, 8.0) * s), Icon::Triangle, p.warn);
        }
    }
}

/// How a row's number is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberTone {
    /// A plain row: `faint`.
    Plain,
    /// A tinted row (PC, error, …): `muted` (`faint` lives on panel only).
    Tinted,
    /// The caret's row: `ink`, 600.
    Caret,
}

/// The colour of a number and whether it is set in 600.
pub fn number_color(tone: NumberTone, p: &Palette) -> (Color32, bool) {
    match tone {
        NumberTone::Plain => (p.faint, false),
        NumberTone::Tinted => (p.muted, false),
        NumberTone::Caret => (p.ink, true),
    }
}

/// The tooltip of the gutter on 1-based `line` (texts unchanged since the
/// old editor; set in the Body role, title in 600).
pub(super) fn tooltip(ui: &mut egui::Ui, line: u32, markers: &Markers, p: &Palette) {
    use crate::wb::TypeRole;
    use crate::wb::text::{self, Weight};
    ui.set_max_width(crate::wb::metrics::text_w(ui, 380.0, false));
    let body = text::font(ui, TypeRole::Body);
    let title = text::font_weighted(ui, TypeRole::Body, Weight::Bold);
    ui.label(RichText::new(format!("Line {line}")).font(title).color(p.ink));
    if markers.pc_line == Some(line) {
        let pc = format!("Next instruction to run is on this line (PC = 0x{:08x}).", markers.pc);
        ui.label(RichText::new(pc).font(body.clone()).color(p.body));
    }
    let has_bp = markers.breakpoints.contains(&line) || markers.disabled.contains(&line);
    let hint = match &markers.code_lines {
        _ if has_bp => "Breakpoint: execution pauses before this line runs. Click to remove it.",
        Some(lines) if !lines.contains(&line) => {
            "No instruction was assembled from this line, so it cannot have a breakpoint."
        }
        Some(_) => "Click to set a breakpoint: execution will pause before this line runs.",
        None => "Click to toggle a breakpoint (breakpoints need an assembled program: press F3).",
    };
    ui.label(RichText::new(hint).font(body.clone()).color(p.muted));
    if let Some(diags) = markers.diags.get(&line) {
        ui.separator();
        for d in diags {
            diag_line(ui, d, &body, p);
        }
    }
}

/// `✖ Error: …` / `⚠ Warning: …` in the severity's colour, the icon painted.
pub fn diag_line(ui: &mut egui::Ui, d: &DiagMark, font: &egui::FontId, p: &Palette) {
    let (icon, kind, color) = match d.severity {
        Severity::Error => (Icon::Cross, "Error", p.error),
        Severity::Warning => (Icon::Warn, "Warning", p.warn),
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0 * metrics(ui).s;
        icons::inline(ui, icon, font.size * 0.8, color);
        ui.label(RichText::new(format!("{kind}: {}", d.message)).font(font.clone()).color(color));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_marker_per_row_by_priority() {
        use Severity::{Error, Warning};
        // Breakpoint > PC > error > warning > ghost.
        assert_eq!(mark(Some(true), true, Some(Error), true), Some(Mark::Breakpoint));
        assert_eq!(mark(Some(false), true, Some(Error), true), Some(Mark::DisabledBreakpoint));
        assert_eq!(mark(None, true, Some(Error), true), Some(Mark::Pc));
        assert_eq!(mark(None, false, Some(Error), true), Some(Mark::Error));
        assert_eq!(mark(None, false, Some(Warning), true), Some(Mark::Warning));
        assert_eq!(mark(None, false, None, true), Some(Mark::Ghost));
        assert_eq!(mark(None, false, None, false), None);
    }

    #[test]
    fn numbers_are_grouped_and_wider_from_1000_lines() {
        assert_eq!(number_text(999, 999), "999");
        assert_eq!(number_text(1_184, 1_856), "1,184");
        assert_eq!(number_text(7, 1_000), "7");
        let digit = 7.8; // Plex Mono at 13 px
        let narrow = Geometry::new(999, true, 1.0, digit);
        let wide = Geometry::new(1_000, true, 1.0, digit);
        assert_eq!(narrow.marker_w, MARKER_PX);
        // At the board's sizes: 32 / 50 px of numbers, then 14 px of padding.
        assert_eq!(narrow.numbers_w, NUMBERS_PX + NUMBER_PAD_PX);
        assert_eq!(wide.numbers_w, WIDE_NUMBERS_PX + NUMBER_PAD_PX);
        assert_eq!(Geometry::new(54, false, 1.0, digit).width, MARKER_PX);
        // The numbers never run into the marker column, even in a larger font.
        let big = Geometry::new(1_000, true, 1.0, 12.0);
        assert!(big.numbers_w - big.pad >= 5.0 * 12.0, "{big:?}");
        // Scaled with the code size.
        assert!((Geometry::new(54, true, 14.0 / 13.0, digit).marker_w - MARKER_PX * 14.0 / 13.0).abs() < 1e-4);
    }

    #[test]
    fn number_tones() {
        for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
            assert_eq!(number_color(NumberTone::Plain, &p), (p.faint, false));
            assert_eq!(number_color(NumberTone::Tinted, &p), (p.muted, false));
            assert_eq!(number_color(NumberTone::Caret, &p), (p.ink, true));
        }
    }
}
