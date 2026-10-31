//! Editing memory (RB §6.4), shared by the Memory and Stack tabs.
//!
//! * [`MemEdit`] is the edit itself: the cell, the text typed so far, the
//!   preview of what Enter would write ([`MemEdit::validate`]) and the commit,
//!   which goes through `Machine::edit_memory` (so Back undoes it), marks the
//!   state edited (it drops the recorded future) and logs the change.
//! * [`cell_field`] is the text field drawn over the edited cell: Enter
//!   applies a valid value (an invalid one keeps the field open), Esc
//!   cancels, clicking away applies a valid value or cancels the edit.
//! * [`edit_card`] is the card below the table: what is edited and where, the
//!   live preview or the parser's error, and the line Messages will log. It
//!   reports what the field did this frame ([`EditCardOutcome`]).

use super::model::{label_with_offset, nearest_label, peek_u64};
use crate::format::{self, NumFormat};
use crate::panels::registers::values;
use crate::panels::{LogKind, LogSource, PanelCtx};
use crate::status_bar::NoteKind;
use crate::theme::palette;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, TypeRole, metrics};
use eframe::egui::text::{CCursor, CCursorRange, TextFormat, TextWrapping};
use eframe::egui::{self, Color32, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use mips_core::Machine;
use mips_core::program::Symbol;

/// What a refused edit says while the program runs.
pub const PAUSE_TO_EDIT: &str = "Pause the program to edit memory.";

/// The keys that apply and cancel an edit (the card's first line).
pub const KEYS_HINT: &str = "Enter = apply, Esc = cancel.";

/// Added to the log line when an edit lands on an assembled instruction.
/// The Text Segment reads the live word, so its Code and Basic columns show
/// the new instruction (highlighted as changed); only its Source column keeps
/// the statement that was assembled there.
pub const INSTRUCTION_EDIT_NOTE: &str = " The CPU will execute the new word; the Text Segment shows its machine code \
                                         and disassembly highlighted as changed (the Source column still shows the \
                                         original line).";

/// The memory cell being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemEditKey {
    Word(u32),
    Byte(u32),
    /// The 8-byte double at this (8-aligned) address, low word first.
    Double(u32),
}

impl MemEditKey {
    /// Address of the first byte.
    pub fn addr(self) -> u32 {
        match self {
            MemEditKey::Word(a) | MemEditKey::Byte(a) | MemEditKey::Double(a) => a,
        }
    }

    /// Bytes the cell holds.
    pub fn size(self) -> u32 {
        match self {
            MemEditKey::Word(_) => 4,
            MemEditKey::Byte(_) => 1,
            MemEditKey::Double(_) => 8,
        }
    }

    /// "word", "byte" or "double" (the card's title).
    pub fn noun(self) -> &'static str {
        match self {
            MemEditKey::Word(_) => "word",
            MemEditKey::Byte(_) => "byte",
            MemEditKey::Double(_) => "double",
        }
    }
}

/// A memory edit in progress.
#[derive(Clone, Debug)]
pub struct MemEdit {
    pub key: MemEditKey,
    pub text: String,
    /// Why the text cannot be written (kept up to date by [`edit_card`]).
    pub error: Option<String>,
    /// The memory format the text is read in (a plain number is a float in Float).
    fmt: NumFormat,
    /// An assembled instruction lives in the edited word (the log line says what that means).
    code: bool,
    /// Focus the field and select its text the next time it is drawn.
    focus_pending: bool,
    /// What the field did this frame; [`edit_card`] reports and resets it.
    outcome: EditCardOutcome,
}

/// What a valid edit writes.
#[derive(Clone, Debug, PartialEq)]
pub struct MemEditPreview {
    /// The bytes written from the edited address on (little-endian).
    pub bytes: Vec<u8>,
    /// "Preview: 2 → 0x00000002 · signed 2 · unsigned 2".
    pub text: String,
    /// The line Messages logs on Enter.
    pub log_line: String,
}

impl MemEdit {
    /// An edit of `key`, starting from its current value in hex.
    #[cfg(test)]
    pub fn new(key: MemEditKey, machine: &Machine) -> Self {
        Self::with_format(key, machine, NumFormat::Hex)
    }

    /// An edit of `key`, starting from its current value written in `fmt`
    /// (the text round-trips: Enter without changes writes the same value).
    pub fn with_format(key: MemEditKey, machine: &Machine, fmt: NumFormat) -> Self {
        let mem = &machine.mem;
        let text = match key {
            MemEditKey::Word(a) => values::edit_text(mem.peek_u32(a), fmt),
            MemEditKey::Byte(a) => values::byte_edit_text(mem.peek_u8(a), fmt),
            MemEditKey::Double(a) => values::double_edit_text(peek_u64(mem, a)),
        };
        let code = machine.program.as_ref().is_some_and(|p| p.text_at(key.addr() & !3).is_some());
        Self { key, text, error: None, fmt, code, focus_pending: true, outcome: EditCardOutcome::Open }
    }

    /// The memory format the text is read in.
    #[cfg(test)]
    pub fn format(&self) -> NumFormat {
        self.fmt
    }

    /// Parse the text into the bytes to write, the preview line and the log line.
    pub fn validate(&self) -> Result<MemEditPreview, String> {
        let (bytes, text, line) = self.parse()?;
        let log_line = if self.code { format!("{line}{INSTRUCTION_EDIT_NOTE}") } else { line };
        Ok(MemEditPreview { bytes, text, log_line })
    }

    /// The bytes, the preview and the log line without the instruction note.
    fn parse(&self) -> Result<(Vec<u8>, String, String), String> {
        let typed = self.text.trim();
        match self.key {
            MemEditKey::Word(a) => {
                let v = values::parse_input(&self.text, self.fmt)?;
                let preview = format!("Preview: {typed} → {} · signed {} · unsigned {v}", format::hex32(v), v as i32);
                let line = format!("Memory word at {} set to {} ({}).", format::hex32(a), format::hex32(v), v as i32);
                Ok((v.to_le_bytes().to_vec(), preview, line))
            }
            MemEditKey::Byte(a) => {
                let b = values::parse_byte_input(&self.text, self.fmt)?;
                let preview = format!("Preview: {typed} → 0x{b:02x} · signed {} · unsigned {b}", b as i8);
                let line = format!("Memory byte at {} set to 0x{b:02x} ({b}).", format::hex32(a));
                Ok((vec![b], preview, line))
            }
            MemEditKey::Double(a) => {
                let bits = values::parse_f64_input(&self.text)?;
                let (lo, hi) = (format::hex32(bits as u32), format::hex32((bits >> 32) as u32));
                let preview = format!("Preview: {typed} → 0x{bits:016x} · low word {lo}, high word {hi}");
                let line = format!(
                    "Memory doubleword at {} set to {} (0x{bits:016x}; low word {lo}, high word {hi}).",
                    format::hex32(a),
                    format::double_text(f64::from_bits(bits)),
                );
                Ok((bits.to_le_bytes().to_vec(), preview, line))
            }
        }
    }

    /// Write the edit: `edit_memory` (one undoable record, so Back undoes it),
    /// `mark_state_edited`, the log line in Messages and a status note.
    /// Refused while the program runs and when the text is not a value.
    pub fn commit(&self, cx: &mut PanelCtx) -> Result<(), String> {
        if !cx.can_edit_state() {
            return Err(PAUSE_TO_EDIT.to_string());
        }
        let preview = self.validate()?;
        cx.machine.edit_memory(self.key.addr(), &preview.bytes);
        cx.mark_state_edited();
        let note = preview.log_line.strip_suffix(INSTRUCTION_EDIT_NOTE).unwrap_or(&preview.log_line).to_string();
        cx.log.push_from(LogSource::Edit, LogKind::Info, preview.log_line);
        cx.note(NoteKind::Success, note);
        Ok(())
    }

    /// The third line of the card: the log line to come, or how to fix the text.
    pub fn card_note(&self, preview: &Result<MemEditPreview, String>) -> String {
        match preview {
            Ok(p) => format!("On Enter, Messages logs: “{}”", p.log_line),
            Err(_) if matches!(self.key, MemEditKey::Double(_)) => {
                "Use a dot for decimals · 0x… (up to 16 hex digits) sets the raw 64-bit pattern".to_string()
            }
            Err(_) => {
                "Enter keeps the editor open until the value fits · clicking away cancels with “Edit cancelled: …”"
                    .to_string()
            }
        }
    }

    /// "Editing word 0x10010060".
    pub fn title(&self) -> String {
        format!("Editing {} {}", self.key.noun(), format::hex32(self.key.addr()))
    }
}

/// The card's where-text: the nearest label with its offset, then the
/// format ("results+8 · Hex"; just "Hex" when no label is near).
pub fn where_text(symbols: &[Symbol], key: MemEditKey, format_label: &str) -> String {
    match nearest_label(symbols, key.addr(), 4096) {
        Some((name, off)) => format!("{} · {format_label}", label_with_offset(name, off)),
        None => format_label.to_string(),
    }
}

/// What happened to the edit card this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditCardOutcome {
    /// Still editing.
    Open,
    /// Apply the text: Enter with a valid value, or a click elsewhere
    /// ([`MemEdit::commit`] refuses an invalid value: "Edit cancelled: …").
    Saved,
    /// Escape.
    Cancelled,
}

/// The text field over the edited cell `rect`: `input_bg`, a 2 px `accent`
/// (valid) or `error` (invalid) outline, semi-bold text. Records Enter / Esc /
/// clicking away for [`edit_card`] to report.
pub fn cell_field(ui: &mut Ui, rect: Rect, edit: &mut MemEdit) -> Response {
    let p = palette(ui);
    let valid = edit.validate().is_ok();
    let line = if valid { p.accent } else { p.error };
    ui.painter().rect_filled(rect, 0.0, p.input_bg);
    let font = text::font_weighted(ui, TypeRole::ValuesSmall, Weight::SemiBold);
    let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
    let pad = 4.0;
    let inner = Rect::from_center_size(rect.center(), vec2((rect.width() - 2.0 * pad).max(1.0), row));
    let field = egui::TextEdit::singleline(&mut edit.text)
        .id_salt(("mem-edit-field", edit.key.addr(), edit.key.size()))
        .font(font)
        .text_color(if valid { p.ink } else { p.error })
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(inner.width());
    let output = ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| field.show(ui)).inner;
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, line), StrokeKind::Inside);
    let response = output.response.response.clone();
    let response = response.on_hover_text(KEYS_HINT);
    if edit.focus_pending {
        edit.focus_pending = false;
        response.request_focus();
        let mut state = output.state;
        let len = edit.text.chars().count();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
        state.store(ui.ctx(), response.id);
        return response;
    }
    if response.changed() {
        edit.error = None;
        // The card below shows the new preview in this frame's last pass.
        ui.ctx().request_repaint();
    }
    if response.lost_focus() {
        let (enter, escape) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        edit.outcome = if escape {
            EditCardOutcome::Cancelled
        } else if enter {
            match edit.validate() {
                Ok(_) => EditCardOutcome::Saved,
                Err(e) => {
                    // Keep the field open, focused, until the value fits.
                    edit.error = Some(e);
                    edit.focus_pending = true;
                    ui.ctx().request_repaint();
                    EditCardOutcome::Open
                }
            }
        } else {
            EditCardOutcome::Saved
        };
    }
    response
}

/// Layout of the card's first line (title, where-text, keys hint).
struct TitleLine {
    title: GlyphText,
    place: GlyphText,
    keys: GlyphText,
    gap: f32,
}

/// Draw the edit card for `edit` (`where_text` names the cell, see
/// [`where_text`]) and report what the cell's field did this frame: Saved
/// (apply the text with [`MemEdit::commit`]), Cancelled, or Open.
///
/// The card: 2 px `accent` (valid) / `error` (invalid) border, `panel`,
/// `shadow_pop`, padding 6 × 10; line 1 the bold title, the where-text (Mono
/// 11.5 `muted`) and "Enter = apply, Esc = cancel."; line 2 the preview in
/// `ok` or the parser's error in `error` (600); line 3 (11.5 `muted`) the
/// log line to come or how to fix the text.
pub fn edit_card(ui: &mut Ui, edit: &mut MemEdit, where_text: &str) -> EditCardOutcome {
    let p = palette(ui);
    let s = metrics(ui).s;
    let preview = edit.validate();
    edit.error = preview.as_ref().err().cloned();
    let line = if preview.is_ok() { p.accent } else { p.error };
    let frame =
        wb::popover_frame(&p, line).inner_margin(Margin::symmetric((10.0 * s).round() as i8, (6.0 * s).round() as i8));
    let width = ui.available_width();
    frame.show(ui, |ui| {
        let inner_w = (width - 2.0 * (10.0 * s).round() - 4.0).max(40.0);
        ui.set_width(inner_w);
        ui.spacing_mut().item_spacing.y = 3.0 * s;
        // 12 px text on a 17 px line (RB §6.4).
        let line_h = 17.0 / 12.0 * text::font(ui, TypeRole::Ui).size;
        let ui_format = |ui: &Ui, weight: Weight, color: Color32| {
            let mut f = text::format_with(text::font_weighted(ui, TypeRole::Ui, weight), TypeRole::Ui, color);
            f.line_height = Some(line_h);
            f
        };
        let one = |ui: &Ui, t: &str, f: TextFormat, room: f32| {
            text::layout_glyphs(ui.ctx(), &[(t, f)], TextWrapping::truncate_at_width(room.max(1.0)))
        };
        // Line 1.
        let gap = 8.0 * s;
        let keys = one(ui, KEYS_HINT, ui_format(ui, Weight::Regular, p.muted), inner_w);
        let title = one(ui, &edit.title(), ui_format(ui, Weight::Bold, p.ink), inner_w - keys.size().x - gap);
        let place_format = text::format(ui, TypeRole::MonoSmall, p.muted);
        let place_room = inner_w - keys.size().x - title.size().x - 2.0 * gap;
        let place = one(ui, where_text, place_format, place_room);
        title_line(ui, &TitleLine { title, place, keys, gap }, inner_w, line_h);
        // Line 2: the preview or the error.
        let (status, color) = match &preview {
            Ok(pv) => (pv.text.as_str(), p.ok),
            Err(e) => (e.as_str(), p.error),
        };
        let wrap = TextWrapping::wrap_at_width(inner_w);
        let laid = text::layout_glyphs(ui.ctx(), &[(status, ui_format(ui, Weight::SemiBold, color))], wrap.clone());
        paint_block(ui, &laid, color);
        // Line 3.
        let note = edit.card_note(&preview);
        let laid = text::glyph_text(ui, TypeRole::Caption, &note, p.muted, wrap);
        paint_block(ui, &laid, p.muted);
    });
    std::mem::replace(&mut edit.outcome, EditCardOutcome::Open)
}

fn title_line(ui: &mut Ui, l: &TitleLine, width: f32, line_h: f32) {
    let p = palette(ui);
    let h = line_h.max(l.title.size().y).max(l.keys.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let cy = rect.center().y;
    l.title.paint(painter, pos2(rect.left(), cy - l.title.size().y / 2.0), p.ink);
    let x = rect.left() + l.title.size().x + l.gap;
    l.place.paint(painter, pos2(x, cy - l.place.size().y / 2.0), p.muted);
    l.keys.paint(painter, pos2(rect.right() - l.keys.size().x, cy - l.keys.size().y / 2.0), p.muted);
}

fn paint_block(ui: &mut Ui, laid: &GlyphText, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::testing::regs::Harness;
    use mips_core::layout::{DATA_BASE, TEXT_BASE};

    fn edit(h: &Harness, key: MemEditKey, fmt: NumFormat, text: &str) -> MemEdit {
        let mut e = MemEdit::with_format(key, &h.machine, fmt);
        e.text = text.to_string();
        e
    }

    #[test]
    fn previews_and_log_lines_are_the_board_texts() {
        let h = Harness::new();
        let p = edit(&h, MemEditKey::Word(DATA_BASE + 0x60), NumFormat::Hex, "2").validate().unwrap();
        assert_eq!(p.bytes, vec![2, 0, 0, 0]);
        assert_eq!(p.text, "Preview: 2 → 0x00000002 · signed 2 · unsigned 2");
        assert_eq!(p.log_line, "Memory word at 0x10010060 set to 0x00000002 (2).");

        let p = edit(&h, MemEditKey::Byte(DATA_BASE + 1), NumFormat::Signed, "-2").validate().unwrap();
        assert_eq!(p.bytes, vec![0xfe]);
        assert_eq!(p.text, "Preview: -2 → 0xfe · signed -2 · unsigned 254");
        assert_eq!(p.log_line, "Memory byte at 0x10010001 set to 0xfe (254).");

        let p = edit(&h, MemEditKey::Double(DATA_BASE + 0x90), NumFormat::Float, "2.5").validate().unwrap();
        assert_eq!(p.bytes, 2.5f64.to_bits().to_le_bytes().to_vec());
        assert_eq!(p.text, "Preview: 2.5 → 0x4004000000000000 · low word 0x00000000, high word 0x40040000");
        assert_eq!(
            p.log_line,
            "Memory doubleword at 0x10010090 set to 2.5 (0x4004000000000000; low word 0x00000000, high word \
             0x40040000)."
        );
        // In the Float format a plain number is a float.
        let p = edit(&h, MemEditKey::Word(DATA_BASE), NumFormat::Float, "2").validate().unwrap();
        assert_eq!(p.bytes, 2.0f32.to_bits().to_le_bytes().to_vec());
        // An edit of an assembled instruction says what the Text Segment shows.
        let p = edit(&h, MemEditKey::Word(TEXT_BASE), NumFormat::Hex, "0").validate().unwrap();
        assert!(p.log_line.ends_with(INSTRUCTION_EDIT_NOTE), "{}", p.log_line);
    }

    #[test]
    fn invalid_texts_explain_themselves() {
        let h = Harness::new();
        let word = edit(&h, MemEditKey::Word(DATA_BASE + 0x60), NumFormat::Hex, "5000000000");
        let err = word.validate().unwrap_err();
        assert_eq!(
            err,
            "'5000000000' does not fit in 32 bits (allowed: -2147483648 to 4294967295, or up to 0xffffffff)."
        );
        assert_eq!(
            word.card_note(&word.validate()),
            "Enter keeps the editor open until the value fits · clicking away cancels with “Edit cancelled: …”"
        );
        let double = edit(&h, MemEditKey::Double(DATA_BASE + 0x90), NumFormat::Float, "2,5");
        let err = double.validate().unwrap_err();
        assert_eq!(err, "'2,5' is not a number. Type a double such as 1.5, -2e-3, inf or nan.");
        assert_eq!(
            double.card_note(&double.validate()),
            "Use a dot for decimals · 0x… (up to 16 hex digits) sets the raw 64-bit pattern"
        );
        let ok = edit(&h, MemEditKey::Word(DATA_BASE + 0x60), NumFormat::Hex, "2");
        assert_eq!(
            ok.card_note(&ok.validate()),
            "On Enter, Messages logs: “Memory word at 0x10010060 set to 0x00000002 (2).”"
        );
        assert_eq!(ok.title(), "Editing word 0x10010060");
        assert_eq!(double.title(), "Editing double 0x10010090");
    }

    #[test]
    fn new_edits_start_from_the_value_in_the_format() {
        let h = Harness::new();
        assert_eq!(MemEdit::new(MemEditKey::Word(DATA_BASE), &h.machine).text, "0x6c6c6548");
        assert_eq!(MemEdit::with_format(MemEditKey::Byte(DATA_BASE), &h.machine, NumFormat::Ascii).text, "'H'");
        let e = MemEdit::with_format(MemEditKey::Word(DATA_BASE + 8), &h.machine, NumFormat::Signed);
        assert_eq!((e.text.as_str(), e.format()), ("1", NumFormat::Signed));
        assert_eq!(e.validate().unwrap().bytes, vec![1, 0, 0, 0], "the starting text round-trips");
    }

    #[test]
    fn where_texts_name_the_nearest_label() {
        let h = Harness::new();
        let symbols = &h.machine.program.as_ref().unwrap().symbols;
        assert_eq!(where_text(symbols, MemEditKey::Word(DATA_BASE + 16), "Hex"), "arr+8 · Hex");
        assert_eq!(where_text(symbols, MemEditKey::Double(DATA_BASE), "Double"), "msg · Double");
        assert_eq!(where_text(symbols, MemEditKey::Word(0x9000_0000), "Hex"), "Hex");
    }

    #[test]
    fn commits_write_log_note_and_mark_the_state_edited() {
        let mut h = Harness::new();
        let e = edit(&h, MemEditKey::Word(DATA_BASE + 4), NumFormat::Hex, "0x12345678");
        let mut cx = h.t.cx();
        e.commit(&mut cx).unwrap();
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), 0x1234_5678);
        assert!(h.chrome.state_edited, "a debugger edit drops the recorded future");
        let last = h.log.entries.last().unwrap();
        assert_eq!(last.text, "Memory word at 0x10010004 set to 0x12345678 (305419896).");
        assert_eq!(last.source, LogSource::Edit);
        let noted =
            matches!(h.actions.last(), Some(crate::panels::Action::Note(NoteKind::Success, t)) if *t == last.text);
        assert!(noted, "{:?}", h.actions);
        // Invalid text and a running program write nothing.
        let bad = edit(&h, MemEditKey::Word(DATA_BASE + 4), NumFormat::Hex, "zz!");
        assert!(bad.commit(&mut h.t.cx()).is_err());
        h.run.running = true;
        let e = edit(&h, MemEditKey::Word(DATA_BASE + 4), NumFormat::Hex, "1");
        assert_eq!(e.commit(&mut h.t.cx()), Err(PAUSE_TO_EDIT.to_string()));
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), 0x1234_5678);
    }

    #[test]
    fn an_edit_is_undone_by_step_back() {
        let mut h = Harness::new();
        let before = h.machine.mem.peek_u32(DATA_BASE + 4);
        let e = edit(&h, MemEditKey::Word(DATA_BASE + 4), NumFormat::Hex, "77");
        e.commit(&mut h.t.cx()).unwrap();
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), 77);
        assert!(h.machine.step_back(), "the edit is one undoable record");
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), before);
    }
}
