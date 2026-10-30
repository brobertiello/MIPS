//! The FPU registers tab (RB §4, boards DockRunBottomFpu and EdgeRunBottomFpu).
//!
//! A Single | Double (pairs) toggle (kept in egui memory), then `$f0`–`$f15`
//! and `$f16`–`$f31` side by side (one column below 420 px): name, raw bits
//! and the value, special values annotated ("NaN (0/0)", "+Infinity",
//! "1e-45 (denormal)", "3.4028235e38 (max)"). In Double mode even rows show
//! the pair's double and odd rows point up at it. The condition flags sit at
//! the bottom as chips that toggle while paused.

use super::popover::{self, EditKind};
use super::{Editing, RegKey, RegTab, View, name_tooltip, note_line, reference_of, tip_row, values};
use crate::format;
use crate::panels::{Action, PanelCtx};
use crate::wb::chip::{ChipKind, chip_with};
use crate::wb::tabs::{SegStyle, segmented};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, Id, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use mips_core::RegTarget;
use mips_core::isa::registers::fpr_name;

/// The header note.
pub const FPU_NOTE: &str = "raw bits + value · long values end in …, full value on hover";
/// Where the Single / Double choice is kept (egui memory, persisted).
pub const DOUBLE_ID: &str = "mips-fpu-double";
/// Below this panel width (board px × chrome scale) the two columns stack.
pub const TWO_COLUMNS_MIN: f32 = 420.0;
/// A flag chip while the program runs.
pub const PAUSE_FOR_FLAGS: &str = "Pause the program to change flags.";

/// A value's text and whether it is special (NaN, an infinity, a denormal),
/// which shows in `warn`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatText {
    pub text: String,
    pub special: bool,
}

fn plain(text: String) -> FloatText {
    FloatText { text, special: false }
}

fn special(text: String) -> FloatText {
    FloatText { text, special: true }
}

/// A single-precision register's value, annotated (RB §4.2).
pub fn single_text(bits: u32) -> FloatText {
    let f = f32::from_bits(bits);
    match bits {
        0x7fc0_0000 => special("NaN (0/0)".into()),
        _ if f.is_nan() => special("NaN".into()),
        0x7f80_0000 => special("+Infinity".into()),
        0xff80_0000 => special("-Infinity".into()),
        0x8000_0000 => plain("-0.0".into()),
        0x7f7f_ffff => plain(format!("{} (max)", format::float_text(f))),
        _ if f.is_subnormal() => special(format!("{} (denormal)", format::float_text(f))),
        _ => plain(format::float_text(f)),
    }
}

/// A double's value, annotated with the f64 limits.
pub fn double_text(bits: u64) -> FloatText {
    let d = f64::from_bits(bits);
    match bits {
        0x7ff8_0000_0000_0000 => special("NaN (0/0)".into()),
        _ if d.is_nan() => special("NaN".into()),
        0x7ff0_0000_0000_0000 => special("+Infinity".into()),
        0xfff0_0000_0000_0000 => special("-Infinity".into()),
        0x8000_0000_0000_0000 => plain("-0.0".into()),
        0x7fef_ffff_ffff_ffff => plain(format!("{} (max)", format::double_text(d))),
        _ if d.is_subnormal() => special(format!("{} (denormal)", format::double_text(d))),
        _ => plain(format::double_text(d)),
    }
}

/// The text of an odd row in Double mode.
pub fn high_half_text(i: usize) -> String {
    format!("↑ high half of ${}", fpr_name(i.saturating_sub(1)))
}

/// What a row shows: (value text, special, muted).
pub fn row_value(cpu: &mips_core::CpuState, i: usize, double: bool) -> (String, bool, bool) {
    if !double {
        let t = single_text(cpu.fpr[i]);
        (t.text, t.special, false)
    } else if i.is_multiple_of(2) {
        let t = double_text(cpu.f64(i).to_bits());
        (t.text, t.special, false)
    } else {
        (high_half_text(i), false, true)
    }
}

/// The FPU tab's view.
#[derive(Clone, Debug, Default)]
pub struct FpuPanel {
    /// Columns in the last frame drawn (1 or 2).
    pub columns: usize,
    /// Switch to Double (pairs) or Single on the next frame (kept in egui memory).
    pub set_double: Option<bool>,
}

impl FpuPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Header, table and flags; the edit popover when it edits an FPU register.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, bounds: Rect) {
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing.y = 6.0 * s;
        let id = Id::new(DOUBLE_ID);
        let mut double = ui.data_mut(|d| d.get_persisted::<bool>(id)).unwrap_or(false);
        if let Some(d) = self.set_double.take() {
            double = d;
            ui.data_mut(|m| m.insert_persisted(id, d));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0 * s;
            let options = [(false, "Single", None), (true, "Double (pairs)", None)];
            if segmented(ui, &mut double, &options, SegStyle::Chip).changed() {
                ui.data_mut(|d| d.insert_persisted(id, double));
            }
            let width = ui.available_width();
            note_line(ui, FPU_NOTE, view.pal.muted, width);
        });
        editing.notice_ui(ui);

        let flags_h = flags_height(ui);
        let table_h = (ui.available_height() - flags_h - 6.0 * s).max(0.0);
        self.columns = if bounds.width() >= TWO_COLUMNS_MIN * s { 2 } else { 1 };
        egui::ScrollArea::vertical()
            .id_salt("mips-fpu-table")
            .max_height(table_h)
            .min_scrolled_height(table_h)
            .auto_shrink([false, false])
            .show(ui, |ui| self.table(ui, cx, view, editing, double));
        flags(ui, cx, view);
        editing.popover_ui(ui, cx, RegTab::Float, bounds);
    }

    fn table(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, double: bool) {
        let s = metrics(ui).s;
        let font = text::font(ui, TypeRole::ValuesSmall);
        // 17.5 px rows (RB §4.1), never shorter than the font's own row.
        let row_h = (17.5 * s).max(ui.fonts_mut(|f| f.row_height(&font)) + 1.0);
        let col_gap = 14.0 * s;
        let width = ui.available_width();
        let cols = self.columns;
        let col_w = (width - col_gap * (cols - 1) as f32) / cols as f32;
        let rows = 32 / cols;
        let (area, _) = ui.allocate_exact_size(vec2(width, rows as f32 * row_h), Sense::hover());
        for i in 0..32 {
            let (col, row) = (i / rows, i % rows);
            let min = area.min + vec2(col as f32 * (col_w + col_gap), row as f32 * row_h);
            let rect = Rect::from_min_size(min, vec2(col_w, row_h));
            if ui.is_rect_visible(rect) || editing.edit.as_ref().is_some_and(|e| e.key.tab() == RegTab::Float) {
                self.row(ui, cx, view, editing, i, rect, double);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        view: &View,
        editing: &mut Editing,
        i: usize,
        rect: Rect,
        double: bool,
    ) {
        let p = &view.pal;
        let font = text::font(ui, TypeRole::ValuesSmall);
        let name_w = crate::wb::metrics::text_w(ui, 40.0, true);
        let hex_w = crate::wb::metrics::text_w(ui, 76.0, true);
        let name_rect = Rect::from_min_size(rect.min, vec2(name_w, rect.height()));
        let hex_rect = Rect::from_min_size(pos2(rect.left() + name_w, rect.top()), vec2(hex_w, rect.height()));
        let value_rect = Rect::from_min_max(pos2(hex_rect.right(), rect.top()), rect.max);
        let id = ui.id().with(("mips-fpu-row", i));
        let name_resp = ui.interact(name_rect, id.with("name"), Sense::click());
        let hex_resp = ui.interact(hex_rect, id.with("hex"), Sense::click());
        let value_resp = ui.interact(value_rect, id.with("value"), Sense::click());

        let cpu = &view.cpu;
        let bits = cpu.fpr[i];
        let pair = i & 30;
        let changed = view.highlight
            && if double {
                cpu.fpr[pair] != view.prev.fpr[pair] || cpu.fpr[pair + 1] != view.prev.fpr[pair + 1]
            } else {
                bits != view.prev.fpr[i]
            };
        let value_key = if double { RegKey::FprDouble(pair) } else { RegKey::FprSingle(i) };
        let bits_key = RegKey::FprBits(i);
        let painter = ui.painter();
        if changed {
            painter.rect_filled(rect, 0.0, p.hi_bg);
            let bar = Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
            painter.rect_filled(bar, 0.0, p.label);
        }
        let (value_text, is_special, muted) = row_value(cpu, i, double);
        // Phosphor inverts the highlight: only #050805 text on it.
        let on_hi = |c: Color32| if changed && p.is_phosphor() { p.chg_value } else { c };
        let name_color = on_hi(p.muted);
        let ink = if changed { p.chg_value } else { p.ink };
        let value_color = on_hi(if is_special {
            p.warn
        } else if muted {
            p.muted
        } else {
            ink
        });
        let cy = rect.center().y;
        let name = format!("${}", fpr_name(i));
        // Just right of the 2 px bar of a changed row.
        painter.text(pos2(rect.left() + 3.0, cy), egui::Align2::LEFT_CENTER, &name, font.clone(), name_color);
        painter.text(pos2(hex_rect.left(), cy), egui::Align2::LEFT_CENTER, format!("{bits:08x}"), font.clone(), ink);
        let room = value_rect.width().max(1.0);
        let laid = value_galley(ui, &value_text, &font, value_color, room);
        let pos = pos2(value_rect.right() - laid.size().x, cy - laid.size().y / 2.0);
        laid.paint(ui.painter(), pos, value_color);
        let cut = laid.galley.elided;
        for key in [bits_key, value_key] {
            if editing.editing(key) {
                let part = if key == bits_key { hex_rect } else { value_rect };
                editing.anchor(key, part);
                ui.painter().rect_stroke(part, 0.0, Stroke::new(2.0, p.accent), StrokeKind::Inside);
            }
        }

        let role = super::model::fpr_role(i);
        let name_resp = name_resp.on_hover_ui(|ui| {
            name_tooltip(ui, view, &name, &role, "Click to open its page in the Reference.");
        });
        if name_resp.clicked() {
            cx.act(Action::ShowReference(reference_of(bits_key)));
        }
        let hex_resp = hex_resp.on_hover_ui(|ui| single_tooltip(ui, view, i, changed));
        if hex_resp.double_clicked() {
            editing.begin(ui, view, bits_key, hex_rect, view.fmt);
        }
        let value_resp = value_resp.on_hover_ui(|ui| {
            if cut || muted || double {
                ui.label(RichText::new(&value_text).monospace());
            }
            if double {
                double_tooltip(ui, view, pair);
            } else {
                single_tooltip(ui, view, i, changed);
            }
        });
        if value_resp.double_clicked() {
            editing.begin(ui, view, value_key, value_rect, view.fmt);
        }
    }
}

/// A value cut to `room` with "…", glyphs (↑) painted.
fn value_galley(ui: &Ui, value: &str, font: &egui::FontId, color: Color32, room: f32) -> text::GlyphText {
    let format = TextFormat { font_id: font.clone(), color, ..Default::default() };
    let mut wrap = TextWrapping::truncate_at_width(room);
    wrap.overflow_character = Some('…');
    text::layout_glyphs(ui.ctx(), &[(value, format)], wrap)
}

/// The tooltip of a single register: every reading of its bits.
fn single_tooltip(ui: &mut Ui, view: &View, i: usize, changed: bool) {
    let bits = view.cpu.fpr[i];
    let prev = view.prev.fpr[i];
    let f = f32::from_bits(bits);
    let name = format!("${}", fpr_name(i));
    ui.set_max_width(420.0);
    ui.label(RichText::new(format!("{name}  (FPU register {i})")).strong());
    ui.label(&super::model::fpr_role(i).usage);
    ui.separator();
    egui::Grid::new("fpr_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        tip_row(ui, "Hex", format::hex32(bits));
        tip_row(ui, "Binary", format::bin32(bits));
        tip_row(ui, "Float", format::float_text(f));
        tip_row(ui, "As integer", format!("{} (unsigned {bits})", bits as i32));
    });
    ui.label(values::explain_f32(bits));
    if changed {
        ui.label(RichText::new(format!("Changed from {}.", format::hex32(prev))).color(view.pal.label));
    }
    ui.label(RichText::new(view.edit_hint()).small().color(view.pal.muted));
}

/// The tooltip of an even/odd pair read as a double.
fn double_tooltip(ui: &mut Ui, view: &View, i: usize) {
    let d = view.cpu.f64(i);
    let dbits = d.to_bits();
    let (lo, hi) = (fpr_name(i), fpr_name(i + 1));
    ui.set_max_width(420.0);
    ui.label(RichText::new(format!("${lo}/${hi} as a double")).strong());
    egui::Grid::new("fpd_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        tip_row(ui, "Value", format::double_text(d));
        tip_row(ui, "64-bit hex", format!("0x{dbits:016x}"));
        tip_row(ui, &format!("Low word (${lo})"), format::hex32(view.cpu.fpr[i]));
        tip_row(ui, &format!("High word (${hi})"), format::hex32(view.cpu.fpr[i + 1]));
    });
    ui.label(values::explain_f64(dbits));
    ui.label(RichText::new(view.edit_hint()).small().color(view.pal.muted));
}

/// Height of the flags row.
fn flags_height(ui: &Ui) -> f32 {
    let s = metrics(ui).s;
    let caption = text::font(ui, TypeRole::Caption);
    ui.fonts_mut(|f| f.row_height(&caption)) + 4.0 * s + 4.0
}

/// "Condition flags" and the eight flag chips ("0 ✓" when set).
fn flags(ui: &mut Ui, cx: &mut PanelCtx, view: &View) {
    let s = metrics(ui).s;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0 * s;
        let p = &view.pal;
        let font = text::font_weighted(ui, TypeRole::Ui, Weight::Bold);
        let laid = text::layout_glyphs(
            ui.ctx(),
            &[("Condition flags", text::format_with(font, TypeRole::Ui, p.ink))],
            TextWrapping::no_max_width(),
        );
        let (rect, label) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), rect.min, p.ink);
        label.on_hover_text(
            "Eight true/false flags set by comparisons (c.eq.s, c.lt.d, c.le.s cc, ...) and tested by \
             bc1t / bc1f and movt / movf. Without a number, comparisons use flag 0.",
        );
        ui.spacing_mut().item_spacing.x = 4.0 * s;
        for cc in 0..8u8 {
            let on = view.cpu.fcc(usize::from(cc));
            let label = if on { format!("{cc} ✓") } else { cc.to_string() };
            let kind = if on { ChipKind::On } else { ChipKind::Off };
            let resp = chip_with(ui, &label, kind, true);
            let resp = if view.editable {
                resp.on_hover_text(format!(
                    "Flag {cc} is {}. {}\nExample: c.lt.s {cc}, $f0, $f2 sets it when $f0 < $f2; \
                     bc1t {cc}, label branches when it is 1. Click to toggle.",
                    if on { "1 (true)" } else { "0 (false)" },
                    super::model::fcc_role(usize::from(cc)).usage
                ))
            } else {
                resp.on_hover_text(PAUSE_FOR_FLAGS)
            };
            if resp.clicked() && view.editable {
                let target = RegTarget::Fcc(cc);
                let value = u64::from(!on);
                popover::commit(cx, target, EditKind::Int(crate::format::NumFormat::Hex), value);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row per line of the RB §4.2 table.
    #[test]
    fn special_values_are_annotated() {
        let t = |bits: u32| single_text(bits);
        assert_eq!(t(0x7fc0_0000), special("NaN (0/0)".into()));
        assert_eq!(t(0x7fc0_0001), special("NaN".into()));
        assert_eq!(t(0xffc0_0000), special("NaN".into()));
        assert_eq!(t(0x7f80_0000), special("+Infinity".into()));
        assert_eq!(t(0xff80_0000), special("-Infinity".into()));
        assert_eq!(t(0x8000_0000), plain("-0.0".into()));
        assert_eq!(t(0x0000_0001), special("1e-45 (denormal)".into()));
        assert_eq!(t(0x7f7f_ffff), plain("3.4028235e38 (max)".into()));
        assert_eq!(t(0x4049_0fdb), plain("3.1415927".into()));
        assert_eq!(t(0), plain("0.0".into()));
        let d = |v: f64| double_text(v.to_bits());
        assert_eq!(d(f64::from_bits(0x7ff8_0000_0000_0000)), special("NaN (0/0)".into()));
        assert_eq!(d(f64::INFINITY), special("+Infinity".into()));
        assert_eq!(d(f64::NEG_INFINITY), special("-Infinity".into()));
        assert_eq!(d(-0.0), plain("-0.0".into()));
        assert_eq!(d(f64::MAX), plain("1.7976931348623157e308 (max)".into()));
        assert_eq!(d(f64::from_bits(1)), special("5e-324 (denormal)".into()));
        assert_eq!(d(std::f64::consts::PI), plain("3.141592653589793".into()));
    }

    #[test]
    fn double_mode_points_odd_rows_at_their_pair() {
        let mut cpu = mips_core::CpuState::reset(mips_core::layout::TEXT_BASE);
        cpu.set_f64(12, std::f64::consts::PI);
        assert_eq!(row_value(&cpu, 12, true), ("3.141592653589793".into(), false, false));
        assert_eq!(row_value(&cpu, 13, true), ("↑ high half of $f12".into(), false, true));
        assert_eq!(row_value(&cpu, 12, false).0, format::float_text(f32::from_bits(cpu.fpr[12])));
    }
}
