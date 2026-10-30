//! The register edit popover (RB §3.5, board EdgeRunBottomRegisters).
//!
//! An `Area` anchored 4 px below the edited cell: 270 px wide, `panel` fill,
//! a 2 px `accent` border while the text is valid (`error` while not),
//! `shadow_pop`, padding 8 × 10. Row 1 is "{name} =" and the field, row 2 the
//! live preview (`= 0x… · signed … · unsigned …`, in `ok`) or the parser's
//! error (in `error`), row 3 the keys. Enter saves (an invalid value keeps the
//! popover open), Esc cancels, clicking elsewhere saves a valid value or
//! cancels. Saving writes through `Machine::edit_registers` (one undoable
//! record: Back undoes it) and `mark_state_edited` (it drops the recorded
//! future), logs the change and shows it as a status note.

use super::values;
use crate::format::{self, NumFormat};
use crate::panels::log::LogSource;
use crate::panels::{LogKind, PanelCtx};
use crate::status_bar::NoteKind;
use crate::theme::palette;
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics, popover_frame};
use eframe::egui::text::{CCursor, CCursorRange, TextWrapping};
use eframe::egui::{self, Area, Id, Key, Margin, Order, Rect, Sense, Ui, pos2, vec2};
use mips_core::RegTarget;
use mips_core::isa::registers::{cp0_name, fpr_name, gpr_name};
use mips_core::layout::TEXT_BASE;

/// The register edit popover's state.
#[derive(Clone, Debug, PartialEq)]
pub struct EditPopover {
    pub target: RegTarget,
    pub name: String,
    pub text: String,
    pub anchor: Rect,
    pub error: Option<String>,
}

impl EditPopover {
    /// A popover editing `target` (shown as `name`), starting from its current value.
    pub fn new(target: RegTarget, name: impl Into<String>, current: u32, anchor: Rect) -> Self {
        Self { target, name: name.into(), text: format!("0x{current:08x}"), anchor, error: None }
    }
}

/// What happened to the popover this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverOutcome {
    Open,
    Saved(u32),
    Cancelled,
}

/// How the typed text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    /// A 32-bit value; bare numbers are read in this format (`values::parse_input`).
    Int(NumFormat),
    /// The raw bits of an FPU register.
    Bits,
    /// A single-precision float (`0x…` = raw bits).
    Single,
    /// The double in an even/odd FPU pair (`0x…` = the 64-bit pattern).
    Double,
}

/// How a target is edited when nothing else says so: FPU registers as
/// singles, everything else as a 32-bit value in `fmt`.
pub fn default_kind(target: RegTarget, fmt: NumFormat) -> EditKind {
    match target {
        RegTarget::Fpr(_) => EditKind::Single,
        _ => EditKind::Int(fmt),
    }
}

/// Read `text` as `kind`: the value (64 bits for a double) or the parser's error.
pub fn parse(kind: EditKind, text: &str) -> Result<u64, String> {
    match kind {
        EditKind::Int(fmt) => values::parse_input(text, fmt).map(u64::from),
        EditKind::Bits => values::parse_input(text, NumFormat::Hex).map(u64::from),
        EditKind::Single => values::parse_f32_input(text).map(u64::from),
        EditKind::Double => values::parse_f64_input(text),
    }
}

/// The live preview of a valid value: `= 0x0000002a · signed 42 · unsigned 42`.
pub fn preview(kind: EditKind, value: u64) -> String {
    let v = value as u32;
    match kind {
        EditKind::Int(_) => format!("= 0x{v:08x} · signed {} · unsigned {v}", v as i32),
        EditKind::Bits | EditKind::Single => format!("= 0x{v:08x} · {}", format::float_text(f32::from_bits(v))),
        EditKind::Double => format!("= 0x{value:016x} · {}", format::double_text(f64::from_bits(value))),
    }
}

/// The keys line; "Back undoes the change" only when edits can be undone.
pub fn keys_hint(undo: bool) -> &'static str {
    if undo { "Enter saves · Esc cancels · Back undoes the change" } else { "Enter saves · Esc cancels" }
}

/// What a save writes: `(target, value)` pairs (a double writes its pair).
pub fn writes(target: RegTarget, kind: EditKind, value: u64) -> Vec<(RegTarget, u32)> {
    match (target, kind) {
        (RegTarget::Fpr(i), EditKind::Double) => {
            let i = i & 30;
            vec![(RegTarget::Fpr(i), value as u32), (RegTarget::Fpr(i + 1), (value >> 32) as u32)]
        }
        _ => vec![(target, value as u32)],
    }
}

/// The log line of a save (the wording the Registers panel always used).
pub fn message(target: RegTarget, kind: EditKind, value: u64) -> String {
    let v = value as u32;
    match target {
        RegTarget::Gpr(i) => format!("${} set to {} ({}).", gpr_name(usize::from(i)), format::hex32(v), v as i32),
        RegTarget::Pc => {
            let mut msg = format!("PC set to {}: execution continues there.", format::hex32(v));
            if !v.is_multiple_of(4) {
                msg.push_str(" Warning: it is not a multiple of 4, so the next step raises an address error.");
            } else if v < TEXT_BASE {
                msg.push_str(" Warning: that is reserved memory, so the next step raises an address error.");
            }
            msg
        }
        RegTarget::Hi => format!("HI set to {}.", format::hex32(v)),
        RegTarget::Lo => format!("LO set to {}.", format::hex32(v)),
        RegTarget::Fpr(i) => {
            let i = usize::from(i);
            match kind {
                EditKind::Double => {
                    let i = i & 30;
                    format!(
                        "${}/${} set to the double {} (0x{value:016x}).",
                        fpr_name(i),
                        fpr_name(i + 1),
                        format::double_text(f64::from_bits(value))
                    )
                }
                EditKind::Single => {
                    format!("${} set to {} ({}).", fpr_name(i), format::float_text(f32::from_bits(v)), format::hex32(v))
                }
                _ => {
                    format!("${} set to {} ({}).", fpr_name(i), format::hex32(v), format::float_text(f32::from_bits(v)))
                }
            }
        }
        RegTarget::Fcc(cc) => format!("FPU condition flag {cc} set to {}.", u8::from(v != 0)),
        RegTarget::Cp0(n) => format!("CP0 {} (${n}) set to {}.", cp0_name(usize::from(n)), format::hex32(v)),
    }
}

/// Write a saved value: one undoable `edit_registers` record, the recorded
/// future dropped, a log line and a status note. Returns the log line.
pub fn commit(cx: &mut PanelCtx, target: RegTarget, kind: EditKind, value: u64) -> String {
    let msg = message(target, kind, value);
    apply(cx, &writes(target, kind, value), msg.clone());
    msg
}

/// Write `edits` as one undoable record, drop the recorded future, log `msg`
/// and show it as a status note (every register edit and bit toggle).
pub fn apply(cx: &mut PanelCtx, edits: &[(RegTarget, u32)], msg: String) {
    cx.machine.edit_registers(edits);
    cx.mark_state_edited();
    cx.log.push_from(LogSource::Edit, LogKind::Info, msg.clone());
    cx.note(NoteKind::Success, msg);
}

/// Forget the open state of `target`'s popover, so the next one starts
/// fresh (focused, its text selected).
pub fn reset(ctx: &egui::Context, target: RegTarget) {
    let opened = Id::new(("mips-reg-popover", target_salt(target))).with("opened");
    ctx.data_mut(|d| d.remove::<bool>(opened));
}

/// A stable id part for a target.
fn target_salt(t: RegTarget) -> (u8, u8) {
    match t {
        RegTarget::Gpr(i) => (0, i),
        RegTarget::Pc => (1, 0),
        RegTarget::Hi => (2, 0),
        RegTarget::Lo => (3, 0),
        RegTarget::Fpr(i) => (4, i),
        RegTarget::Fcc(i) => (5, i),
        RegTarget::Cp0(i) => (6, i),
    }
}

/// Draw the popover; saving commits through `edit_registers` and `mark_state_edited`.
pub fn show(ui: &mut Ui, pop: &mut EditPopover, cx: &mut PanelCtx) -> PopoverOutcome {
    let kind = default_kind(pop.target, cx.settings.reg_format);
    let bounds = ui.clip_rect();
    show_in(ui, pop, cx, kind, bounds)
}

/// [`show`] reading the text as `kind`, kept inside `bounds` (the dock).
///
/// After `Cancelled`, `pop.error` holds the reason when the popover closed
/// on a click elsewhere with an invalid value ("Edit cancelled: …"); Esc
/// clears it.
pub fn show_in(ui: &mut Ui, pop: &mut EditPopover, cx: &mut PanelCtx, kind: EditKind, bounds: Rect) -> PopoverOutcome {
    let ctx = ui.ctx().clone();
    let p = palette(ui);
    let s = metrics(ui).s;
    let salt = target_salt(pop.target);
    let area_id = Id::new(("mips-reg-popover", salt));
    let field_id = Id::new(("mips-reg-popover-field", salt));
    let opened = area_id.with("opened");
    let first = !ctx.data(|d| d.get_temp::<bool>(opened).unwrap_or(false));
    let pad = vec2(10.0, 8.0) * s;
    let width = crate::wb::metrics::text_w(ui, 270.0, false);
    let undo = cx.machine.history.limit() > 0;
    let pos = pos2(pop.anchor.left(), pop.anchor.bottom() + 4.0 * s);
    let bounds = if bounds.is_positive() { bounds } else { ctx.content_rect() };
    // Last frame's validity styles the field before this frame's typing; the
    // preview and the border below follow the text as typed this frame.
    let mut parsed = parse(kind, &pop.text);
    let state = if parsed.is_ok() { FieldState::Focus } else { FieldState::Error };
    let mut field = None;
    Area::new(area_id).order(Order::Foreground).fixed_pos(pos).constrain_to(bounds).show(&ctx, |ui| {
        let frame = popover_frame(&p, p.accent).inner_margin(Margin::symmetric(pad.x as i8, pad.y as i8));
        let mut prepared = frame.begin(ui);
        let inner = (width - 2.0 * pad.x - 4.0).max(60.0);
        {
            let ui = &mut prepared.content_ui;
            ui.set_width(inner);
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0) * s;
            ui.horizontal(|ui| {
                let font = text::font_weighted(ui, TypeRole::Values, Weight::SemiBold);
                let name = format!("{} =", pop.name);
                let laid = text::layout_glyphs(
                    ui.ctx(),
                    &[(&name, text::format_with(font, TypeRole::Values, p.ink))],
                    TextWrapping::no_max_width(),
                );
                let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
                laid.paint(ui.painter(), rect.min, p.ink);
                let f = Field {
                    text: &mut pop.text,
                    id_salt: field_id,
                    width: Some(ui.available_width()),
                    hint: "",
                    state,
                    role: TypeRole::Values,
                };
                field = Some(text_field_h(ui, f, 24.0));
            });
            parsed = parse(kind, &pop.text);
            let (line, color) = match &parsed {
                Ok(v) => (preview(kind, *v), p.ok),
                Err(e) => (e.clone(), p.error),
            };
            wrapped(ui, &line, color, inner);
            wrapped(ui, keys_hint(undo), p.muted, inner);
        }
        prepared.frame.stroke.color = if parsed.is_ok() { p.accent } else { p.error };
        prepared.end(ui);
    });
    pop.error = parsed.as_ref().err().cloned();
    let Some(response) = field else { return PopoverOutcome::Open };
    let close = |ctx: &egui::Context| ctx.data_mut(|d| d.remove::<bool>(opened));
    if first {
        ctx.data_mut(|d| d.insert_temp(opened, true));
        response.request_focus();
        if let Some(mut st) = egui::TextEdit::load_state(&ctx, response.id) {
            let len = pop.text.chars().count();
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
            st.store(&ctx, response.id);
        }
        return PopoverOutcome::Open;
    }
    if !response.lost_focus() {
        return PopoverOutcome::Open;
    }
    let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    if escape {
        close(&ctx);
        pop.error = None;
        return PopoverOutcome::Cancelled;
    }
    match parse(kind, &pop.text) {
        Ok(v) => {
            close(&ctx);
            commit(cx, pop.target, kind, v);
            PopoverOutcome::Saved(v as u32)
        }
        Err(e) if enter => {
            pop.error = Some(e);
            response.request_focus();
            PopoverOutcome::Open
        }
        Err(e) => {
            close(&ctx);
            pop.error = Some(e);
            PopoverOutcome::Cancelled
        }
    }
}

/// A wrapped line of `Ui` text in `color`.
fn wrapped(ui: &mut Ui, line: &str, color: egui::Color32, width: f32) {
    let laid = text::glyph_text(ui, TypeRole::Ui, line, color, TextWrapping::wrap_at_width(width));
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_show_every_reading_of_a_valid_value() {
        let k = EditKind::Int(NumFormat::Hex);
        assert_eq!(parse(k, "42").map(|v| preview(k, v)).as_deref(), Ok("= 0x0000002a · signed 42 · unsigned 42"));
        assert_eq!(
            parse(k, "-1").map(|v| preview(k, v)).as_deref(),
            Ok("= 0xffffffff · signed -1 · unsigned 4294967295")
        );
        assert_eq!(preview(EditKind::Single, u64::from(1.5f32.to_bits())), "= 0x3fc00000 · 1.5");
        assert_eq!(preview(EditKind::Double, 2.5f64.to_bits()), "= 0x4004000000000000 · 2.5");
        // The parser's own error texts (D43).
        assert_eq!(parse(k, "0x1g"), Err("'0x1g' is not a valid hexadecimal number.".into()));
        assert!(parse(EditKind::Single, "x").unwrap_err().contains("not a number"));
        assert_eq!(parse(EditKind::Bits, "0x3f800000"), Ok(u64::from(1.0f32.to_bits())));
        assert_eq!(parse(EditKind::Int(NumFormat::Float), "2"), Ok(u64::from(2.0f32.to_bits())));
    }

    #[test]
    fn keys_hint_names_back_only_when_edits_can_be_undone() {
        assert_eq!(keys_hint(true), "Enter saves · Esc cancels · Back undoes the change");
        assert_eq!(keys_hint(false), "Enter saves · Esc cancels");
    }

    #[test]
    fn a_double_writes_its_pair() {
        let bits = (-0.125f64).to_bits();
        assert_eq!(
            writes(RegTarget::Fpr(9), EditKind::Double, bits),
            vec![(RegTarget::Fpr(8), bits as u32), (RegTarget::Fpr(9), (bits >> 32) as u32)]
        );
        assert_eq!(writes(RegTarget::Gpr(9), EditKind::Int(NumFormat::Hex), 7), vec![(RegTarget::Gpr(9), 7)]);
        assert_eq!(default_kind(RegTarget::Fpr(3), NumFormat::Hex), EditKind::Single);
        assert_eq!(default_kind(RegTarget::Cp0(14), NumFormat::Signed), EditKind::Int(NumFormat::Signed));
    }

    #[test]
    fn messages_keep_the_old_wording() {
        let int = EditKind::Int(NumFormat::Hex);
        assert_eq!(message(RegTarget::Gpr(9), int, 123), "$t1 set to 0x0000007b (123).");
        assert!(message(RegTarget::Pc, int, 0x0040_0002).contains("not a multiple of 4"));
        assert!(message(RegTarget::Pc, int, 0x10).contains("reserved memory"));
        assert_eq!(message(RegTarget::Lo, int, 16), "LO set to 0x00000010.");
        assert_eq!(message(RegTarget::Cp0(14), int, 4), "CP0 EPC ($14) set to 0x00000004.");
        assert_eq!(message(RegTarget::Fcc(3), int, 1), "FPU condition flag 3 set to 1.");
        assert_eq!(
            message(RegTarget::Fpr(5), EditKind::Single, u64::from(2.5f32.to_bits())),
            "$f5 set to 2.5 (0x40200000)."
        );
        assert_eq!(
            message(RegTarget::Fpr(8), EditKind::Double, (-0.125f64).to_bits()),
            "$f8/$f9 set to the double -0.125 (0xbfc0000000000000)."
        );
    }
}
