//! Assemble dock Encoding tab: how the word selected in the Listing is
//! encoded (WA §5.4.4).
//!
//! It reads `nav.listing_selection` (written every frame by the Listing) and
//! the loaded program. A code word shows its disassembly and source line, the
//! hex word, its bit fields (the opcode on `field`, the destination register
//! on `hi_bg`) with their bit ranges, an info box (format, the operation with
//! this line's operands, little-endian bytes) and, for a word of a
//! pseudo-instruction, the whole expansion. A data word shows its declaration,
//! the label and element it belongs to, and the word read six ways. Under
//! either view, the build's longest expansion (3 words or more). A failed
//! build has no machine code yet; without a selection the tab says how to
//! pick one.

use super::editor::help;
use super::symbols::vars;
use super::text_segment::data_model::DataModel;
use super::{ListingKind, ListingSelection, PanelCtx, TabBadge};
use crate::build_report::Outcome;
use crate::format::float_text;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::bitfields::{self, BitFieldsStyle, FieldBox, FieldTone};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, Margin, Rect, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use mips_core::isa::{self, Category, DisasmOptions, Format, Instr, Op, Syntax};
use mips_core::program::Program;
use std::sync::Arc;

/// No selection (verbatim).
pub const NO_SELECTION: &str = "Click a row in the listing to see how it is encoded.";
/// The failed state (verbatim).
pub const FAILED_TITLE: &str = "No machine code yet.";
pub const FAILED_TEXT: &str = "Once it assembles, the Inspector in the Run stage can decode any hex word.";
/// The data note (verbatim; `data` is bold).
pub const DATA_NOTE: [&str; 3] =
    ["This word is ", "data", ", not an instruction \u{2014} it never runs unless the PC lands here by mistake."];
/// Words an expansion needs to be listed as one of the longest.
pub const LONG_EXPANSION: u8 = 3;
/// Characters of a label kept before "…" in the data view.
const LABEL_KEEP: usize = 12;
const LABEL_MAX: usize = 14;

/// One bit field as the Encoding tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncField {
    pub bits: String,
    pub name: String,
    pub value: String,
    pub width: u8,
    pub tone: FieldTone,
}

/// The field that receives the result: `rt` for loads and immediate ALU
/// operations, `rd` for register operations, `fd` / `ft` / `fs` for the FPU,
/// none for stores, branches, jumps (`jal` writes `$ra` implicitly), traps,
/// `mult`/`div` (HI/LO) and compares.
pub fn dest_field(op: Op) -> Option<&'static str> {
    match op {
        Op::Swc1 | Op::Sdc1 => return None,
        Op::Mfc0 | Op::Mfc1 => return Some("rt"),
        Op::Jalr => return Some("rd"),
        Op::Mtc0 => return Some("rd"),
        Op::Mtc1 => return Some("fs"),
        _ => {}
    }
    match op.category() {
        Category::Store
        | Category::Branch
        | Category::FpBranch
        | Category::Jump
        | Category::Trap
        | Category::System
        | Category::FpCompare => return None,
        _ => {}
    }
    match op.syntax() {
        Syntax::RtImm | Syntax::RtRsImm | Syntax::RtMem | Syntax::RtCp0 | Syntax::RtFs | Syntax::RtRsPosSize => {
            Some("rt")
        }
        Syntax::RdRsRt | Syntax::RdRtRs | Syntax::RdRtSa | Syntax::RdRs | Syntax::RdRt | Syntax::Rd => Some("rd"),
        Syntax::RdRsCc => Some("rd"),
        Syntax::FtMem => Some("ft"),
        Syntax::FdFsFt | Syntax::FdFs | Syntax::FdFsCc | Syntax::FdFsRt => Some("fd"),
        _ => None,
    }
}

/// The fields of `instr`, most significant first, named as on the boards
/// (`op` → `opcode`, a load/store's `imm` → `offset`).
pub fn fields(instr: &Instr) -> Vec<EncField> {
    let dest = dest_field(instr.op);
    let mem = matches!(instr.op.syntax(), Syntax::RtMem | Syntax::FtMem);
    isa::field_layout(instr)
        .into_iter()
        .map(|f| {
            let tone = if f.name == "op" {
                FieldTone::Op
            } else if Some(f.name) == dest {
                FieldTone::Dest
            } else {
                FieldTone::Plain
            };
            let name = match f.name {
                "op" => "opcode",
                "imm" if mem => "offset",
                other => other,
            };
            EncField { bits: f.bits(), name: name.to_string(), value: f.meaning.clone(), width: f.width(), tone }
        })
        .collect()
}

/// `I-type (immediate)` and the other formats.
pub fn format_label(format: Format) -> &'static str {
    match format {
        Format::R => "R-type (register)",
        Format::I => "I-type (immediate)",
        Format::J => "J-type (jump)",
        Format::FR => "FR-type (floating-point register)",
        Format::FI => "FI-type (floating-point immediate)",
        Format::Cop => "Coprocessor (register move)",
    }
}

/// The documented operation, written the board's way: `x = y` → `x ← y`,
/// `MEM32[a]` → `memory[ a ]`.
pub fn board_operation(operation: &str) -> String {
    let mut out = String::with_capacity(operation.len() + 8);
    let mut rest = operation;
    while let Some(start) = rest.find("MEM") {
        let after = &rest[start + 3..];
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if !after[digits..].starts_with('[') {
            out.push_str(&rest[..start + 3]);
            rest = after;
            continue;
        }
        out.push_str(&rest[..start]);
        let inner_start = digits + 1;
        let mut depth = 1;
        let mut end = None;
        for (i, c) in after[inner_start..].char_indices() {
            match c {
                '[' => depth += 1,
                ']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(inner_start + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        out.push_str(&format!("memory[ {} ]", board_operation(after[inner_start..end].trim())));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out.replace(" = ", " \u{2190} ")
}

/// What the instruction does with the operands of its disassembly `text`.
pub fn means(op: Op, text: &str) -> Option<String> {
    let operands = help::parse_operands(text);
    let operands: Vec<&str> = operands.iter().map(String::as_str).collect();
    help::instantiate_operation(op, &operands).map(|o| board_operation(&o))
}

/// The word's bytes in memory order: `00 00 a4 8f`.
pub fn little_endian(word: u32) -> String {
    word.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

/// A float view that tells quiet and signalling NaNs apart.
pub fn float_view(word: u32) -> String {
    let f = f32::from_bits(word);
    if f.is_nan() {
        if word & 0x0040_0000 != 0 { "NaN (quiet)".to_string() } else { "NaN (signalling)".to_string() }
    } else {
        float_text(f)
    }
}

/// The bytes as Latin-1 characters (memory order), plus `(Latin-1 0xff ×4)`
/// when all four are the same byte.
pub fn ascii_view(word: u32) -> String {
    let bytes = word.to_le_bytes();
    let chars: String =
        bytes.iter().map(|&b| if b < 0x20 || (0x7f..0xa0).contains(&b) { '.' } else { char::from(b) }).collect();
    if bytes.iter().all(|&b| b == bytes[0]) { format!("{chars}  (Latin-1 0x{:02x} \u{d7}4)", bytes[0]) } else { chars }
}

/// The six views of a data word (WA §5.4.4).
pub fn data_views(word: u32, addr: u32, opts: &DisasmOptions) -> Vec<(&'static str, String)> {
    let instruction = match isa::decode(word) {
        Some(instr) => isa::disassemble(&instr, addr, opts),
        None => "not a valid MIPS32 instruction".to_string(),
    };
    vec![
        ("hex", format!("0x{word:08x}")),
        ("signed int", (word as i32).to_string()),
        ("unsigned", group_thousands(u64::from(word))),
        ("float", float_view(word)),
        ("ASCII", ascii_view(word)),
        ("as instruction", instruction),
    ]
}

/// `label[index]` for the data word at `addr` (the label cut to 12 characters
/// plus "…" when longer than 14), or `None` when no label's variable holds it.
pub fn data_label(program: &Program, addr: u32) -> Option<String> {
    let end = program.symbols.partition_point(|s| s.addr <= addr);
    let sym = program.symbols[..end].iter().rev().filter(|s| !s.segment().is_code()).find_map(|s| {
        let v = vars::variable_for(program, s)?;
        (addr >= v.addr && addr < v.end().max(v.addr + 1)).then_some((s, v))
    });
    let (sym, v) = sym?;
    let name = if sym.name.chars().count() > LABEL_MAX {
        format!("{}\u{2026}", sym.name.chars().take(LABEL_KEEP).collect::<String>())
    } else {
        sym.name.clone()
    };
    let size = v.kind.element_size().max(1);
    if v.count() <= 1 {
        return Some(name);
    }
    Some(format!("{name}[{}]", group_thousands(u64::from((addr - v.addr) / size))))
}

/// The lines of the expansion that holds the word at text index `index`:
/// `{source}   (line {n})`, then `→ {word}` per word; and which line is the
/// selected word (1-based, `None` for the source line).
pub fn expansion_lines(program: &Program, index: usize, opts: &DisasmOptions) -> (Vec<String>, Option<usize>) {
    let e = &program.text[index];
    let start = index - usize::from(e.expansion_index);
    let len = usize::from(e.expansion_len).max(1);
    let mut lines = vec![format!("{}   (line {})", e.source, group_thousands(u64::from(e.loc.line)))];
    for word in program.text.iter().skip(start).take(len) {
        let text = isa::decode(word.word)
            .map_or_else(|| format!("0x{:08x}", word.word), |i| isa::disassemble(&i, word.addr, opts));
        lines.push(format!("\u{2192} {text}"));
    }
    (lines, Some(usize::from(e.expansion_index) + 1))
}

/// The text index of the first word of the build's longest expansion of at
/// least [`LONG_EXPANSION`] words (the first one on a tie).
pub fn longest_expansion(program: &Program) -> Option<usize> {
    program
        .text
        .iter()
        .enumerate()
        .filter(|(_, e)| e.expansion_index == 0 && e.expansion_len >= LONG_EXPANSION)
        .max_by_key(|(i, e)| (e.expansion_len, std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
}

/// The Encoding tab of the Assemble dock.
#[derive(Default)]
pub struct EncodingPanel {
    /// The .data rows of the loaded program (declaration texts and initial words).
    data: Option<(Arc<Program>, Arc<DataModel>)>,
    longest: Option<(Arc<Program>, Option<usize>)>,
}

impl std::fmt::Debug for EncodingPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodingPanel").finish_non_exhaustive()
    }
}

/// Paint one laid-out text at the cursor.
fn put(ui: &mut Ui, laid: &GlyphText, color: Color32) -> Rect {
    let (rect, _) =
        ui.allocate_exact_size(vec2(laid.size().x.min(ui.available_width()), laid.size().y), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    rect
}

/// A one-line text of `runs`, cut with "…" to the available width.
fn line(ui: &mut Ui, runs: &[(&str, TextFormat)], color: Color32) -> Rect {
    let laid = text::layout_glyphs(ui.ctx(), runs, TextWrapping::truncate_at_width(ui.available_width().max(1.0)));
    put(ui, &laid, color)
}

/// An eyebrow (Eyebrow role, as written: `0x…` stays lower case).
fn eyebrow(ui: &mut Ui, text_: &str, color: Color32) {
    let format = text::format(ui, TypeRole::Eyebrow, color);
    line(ui, &[(text_, format)], color);
}

/// A box with a 1 px dashed (or solid) border and padding 10 × 12.
fn boxed(ui: &mut Ui, dashed: bool, fill: Option<Color32>, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((12.0 * s).round() as i8, (10.0 * s).round() as i8);
    let mut frame = egui::Frame::new().inner_margin(margin);
    if let Some(fill) = fill {
        frame = frame.fill(fill);
    }
    if !dashed && fill.is_none() {
        frame = frame.stroke(Stroke::new(1.0, p.border));
    }
    let response = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0 * s;
        add(ui);
    });
    if dashed {
        wb::table::dashed_rect(ui.painter(), response.response.rect.shrink(0.5), Stroke::new(1.0, p.border));
    }
}

impl EncodingPanel {
    pub fn new() -> Self {
        Self::default()
    }

    fn data_model(&mut self, program: &Arc<Program>) -> Arc<DataModel> {
        if !self.data.as_ref().is_some_and(|(p, _)| Arc::ptr_eq(p, program)) {
            self.data = Some((Arc::clone(program), Arc::new(DataModel::build(program))));
        }
        Arc::clone(&self.data.as_ref().expect("just set").1)
    }

    fn longest(&mut self, program: &Arc<Program>) -> Option<usize> {
        if !self.longest.as_ref().is_some_and(|(p, _)| Arc::ptr_eq(p, program)) {
            self.longest = Some((Arc::clone(program), longest_expansion(program)));
        }
        self.longest.as_ref().and_then(|(_, l)| *l)
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        crate::assemble_stage::stale_strip(ui, cx);
        let s = metrics(ui).s;
        let failed = cx.doc.last_build.as_ref().is_some_and(|b| b.outcome == Outcome::Failed);
        let program = cx.machine.program.clone();
        let selection = cx.nav.listing_selection;
        let reg_names = cx.settings.reg_names;
        ScrollArea::vertical().id_salt("encoding").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::same((14.0 * s).round() as i8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing = vec2(0.0, 12.0 * s);
                if failed {
                    failed_state(ui);
                    return;
                }
                let (Some(program), Some(selection)) = (program, selection) else {
                    no_selection(ui);
                    return;
                };
                let lookup = |a: u32| program.label_at(a).map(str::to_string);
                let opts = DisasmOptions { reg_names, hex_imm: false, symbols: Some(&lookup) };
                let shown = match selection.kind {
                    ListingKind::Code => code_view(ui, &program, selection, &opts),
                    ListingKind::Data => {
                        let model = self.data_model(&program);
                        data_view(ui, &program, &model, selection, &opts)
                    }
                };
                if !shown {
                    no_selection(ui);
                    return;
                }
                if let Some(index) = self.longest(&program) {
                    let p = palette(ui);
                    eyebrow(ui, "LONGEST EXPANSIONS IN THIS FILE", p.muted);
                    let (lines, _) = expansion_lines(&program, index, &opts);
                    expansion_box(ui, &lines, None, TypeRole::CodeHint);
                }
            });
        });
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

/// The failed state: a dashed box with two centred lines.
fn failed_state(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((16.0 * s).round() as i8, (24.0 * s).round() as i8);
    let response = egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.vertical_centered(|ui| {
            for (t, c) in [(FAILED_TITLE, p.body), (FAILED_TEXT, p.muted)] {
                let laid =
                    text::glyph_text(ui, TypeRole::Body13, t, c, TextWrapping::wrap_at_width(ui.available_width()));
                put(ui, &laid, c);
            }
        });
    });
    wb::table::dashed_rect(ui.painter(), response.response.rect.shrink(0.5), Stroke::new(1.0, p.border));
}

/// No selection: one muted centred line.
fn no_selection(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    ui.add_space(24.0 * s);
    ui.vertical_centered(|ui| {
        let laid = text::glyph_text(
            ui,
            TypeRole::Body13,
            NO_SELECTION,
            p.muted,
            TextWrapping::wrap_at_width(ui.available_width()),
        );
        put(ui, &laid, p.muted);
    });
}

/// The big line: BasicL text, then a 12 px muted note on the same baseline.
fn title_line(ui: &mut Ui, big: &str, note: &str, p: &Palette) {
    let bold = text::format(ui, TypeRole::BasicL, p.ink);
    let gap = text::format_with(text::font(ui, TypeRole::BasicL), TypeRole::BasicL, p.ink);
    let small = text::format(ui, TypeRole::Ui, p.muted);
    line(ui, &[(big, bold), (" ", gap), (note, small)], p.ink);
}

/// The code word view; false when the selection is no instruction word.
fn code_view(ui: &mut Ui, program: &Program, sel: ListingSelection, opts: &DisasmOptions) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let Some(index) = program.text_index(sel.addr) else { return false };
    let entry = &program.text[index];
    eyebrow(ui, &format!("SELECTED IN LISTING \u{b7} 0x{:08x}", sel.addr), p.label);
    let instr = isa::decode(entry.word);
    let basic =
        instr.map_or_else(|| ".word (not an instruction)".to_string(), |i| isa::disassemble(&i, sel.addr, opts));
    let source_line = format!("source line {}", group_thousands(u64::from(entry.loc.line)));
    title_line(ui, &basic, &source_line, &p);
    let hex = format!("0x{:08x}", entry.word);
    line(ui, &[(&hex, text::format(ui, TypeRole::HexXL, p.ink))], p.ink);
    let Some(instr) = instr else { return true };

    // The field boxes, then their bit ranges left-aligned under each box.
    let enc = fields(&instr);
    let boxes: Vec<FieldBox> = enc
        .iter()
        .map(|f| FieldBox {
            bits: &f.bits,
            name: &f.name,
            value: &f.value,
            width_bits: f.width,
            tone: f.tone,
            tooltip: Some(&f.value),
        })
        .collect();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0 * s;
        bitfields::bit_fields(ui, &boxes, BitFieldsStyle { show_bits: true, show_ranges: false, compact: false });
        let widths: Vec<u8> = enc.iter().map(|f| f.width).collect();
        let ranges = bitfields::bit_ranges(&widths);
        let width = ui.available_width();
        let font = egui::FontId::new(10.5 * text::scale(ui.style(), true), text::font(ui, TypeRole::CodeHint).family);
        let format = TextFormat { font_id: font.clone(), color: p.faint, ..Default::default() };
        let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font));
        let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
        let edges = bitfields::box_edges(rect.left(), width, &widths);
        for (i, r) in ranges.iter().enumerate() {
            let room = edges[i + 1] - edges[i];
            let laid =
                text::layout_glyphs(ui.ctx(), &[(r, format.clone())], TextWrapping::truncate_at_width(room.max(1.0)));
            laid.paint(ui.painter(), pos2(edges[i], rect.top()), p.faint);
        }
    });

    // Format, Means, Little-endian bytes.
    let body = |ui: &Ui, c: Color32| text::format(ui, TypeRole::Body13, c);
    let bold =
        |ui: &Ui| text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::Bold), TypeRole::Body13, p.ink);
    let mono = text::format_with(text::font(ui, TypeRole::Input), TypeRole::Body13, p.ink);
    let format = format_label(instr.op.info().format);
    let meaning = means(instr.op, &basic);
    let bytes = little_endian(entry.word);
    boxed(ui, false, None, |ui| {
        let wrap = TextWrapping::wrap_at_width(ui.available_width());
        let rows: Vec<Vec<(&str, TextFormat)>> = [
            Some(vec![("Format ", bold(ui)), (format, body(ui, p.ink))]),
            meaning.as_deref().map(|m| vec![("Means ", bold(ui)), (m, body(ui, p.ink))]),
            Some(vec![("Little-endian bytes ", bold(ui)), (bytes.as_str(), mono.clone())]),
        ]
        .into_iter()
        .flatten()
        .collect();
        for runs in rows {
            let laid = text::layout_glyphs(ui.ctx(), &runs, wrap.clone());
            put(ui, &laid, p.ink);
        }
    });

    if entry.is_expanded() {
        eyebrow(ui, "FROM A PSEUDO-INSTRUCTION", p.muted);
        let (lines, current) = expansion_lines(program, index, opts);
        expansion_box(ui, &lines, current, TypeRole::Mono);
    }
    true
}

/// A dashed box of preformatted expansion lines; the `current` line in ink 600.
fn expansion_box(ui: &mut Ui, lines: &[String], current: Option<usize>, role: TypeRole) {
    let p = palette(ui);
    let s = metrics(ui).s;
    // Mono 12.5 / 20 (the pseudo box) or 12 / 19 (the longest expansion).
    let line_h = if role == TypeRole::Mono { 20.0 } else { 19.0 } * text::scale(ui.style(), true);
    boxed(ui, true, None, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let _ = s;
        for (i, l) in lines.iter().enumerate() {
            let strong = current == Some(i);
            let font = if strong { text::font_weighted(ui, role, Weight::SemiBold) } else { text::font(ui, role) };
            let color = if strong || current.is_none() { p.ink } else { p.body };
            let format = TextFormat { line_height: Some(line_h), ..text::format_with(font, role, color) };
            line(ui, &[(l, format)], color);
        }
    });
}

/// The data word view; false when the selection is outside the declarations.
fn data_view(ui: &mut Ui, program: &Program, model: &DataModel, sel: ListingSelection, opts: &DisasmOptions) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let Some(row) = model.row_of_addr(sel.addr).map(|i| &model.rows[i]) else { return false };
    eyebrow(ui, &format!("SELECTED IN LISTING \u{b7} 0x{:08x} \u{b7} DATA", sel.addr), p.label);
    let line_no = format!("line {}", group_thousands(u64::from(row.loc.line)));
    let note = match data_label(program, row.addr) {
        Some(label) => format!("{label} \u{b7} {line_no}"),
        None => line_no,
    };
    title_line(ui, &row.basic, &note, &p);
    // The note box on `raised`, Body 12.5 / 18.
    boxed(ui, false, Some(p.raised), |ui| {
        let plain = text::format(ui, TypeRole::Body, p.ink);
        let bold = text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, p.ink);
        let runs = [(DATA_NOTE[0], plain.clone()), (DATA_NOTE[1], bold), (DATA_NOTE[2], plain)];
        let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(ui.available_width()));
        put(ui, &laid, p.ink);
    });
    // The views: grid 120 | 1fr, 13 / 26, dashed top rules.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let key_w = wb::metrics::text_w(ui, 120.0, false);
        let row_h = (26.0 * s).max(text::row_height(ui, TypeRole::Input) + 6.0 * s).round();
        for (key, value) in data_views(row.word, row.addr, opts) {
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            wb::table::dashed_rule(ui.painter(), rect.top() + 1.0, rect.x_range(), p.dashed);
            let k = text::glyph_text(ui, TypeRole::Body13, key, p.muted, TextWrapping::truncate_at_width(key_w));
            let v = text::layout_glyphs(
                ui.ctx(),
                &[(&value, text::format(ui, TypeRole::Input, p.ink))],
                TextWrapping::truncate_at_width((width - key_w).max(1.0)),
            );
            let cy = rect.center().y + 0.5;
            k.paint(ui.painter(), pos2(rect.left(), cy - k.size().y / 2.0), p.muted);
            v.paint(ui.painter(), pos2(rect.left() + key_w, cy - v.size().y / 2.0), p.ink);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};
    use crate::settings::ThemeChoice;
    use mips_core::assembler::{AsmOptions, assemble_report};
    use mips_core::layout::{DATA_BASE, TEXT_BASE};

    fn op_of(word: u32) -> Instr {
        isa::decode(word).expect("an instruction")
    }

    fn assembled(src: &str) -> Program {
        let r = assemble_report(src, &AsmOptions::default());
        r.program.unwrap_or_else(|| panic!("{:?}", r.diagnostics))
    }

    #[test]
    fn the_destination_field_is_chosen_by_the_instruction() {
        let cases = [
            (Op::Lw, Some("rt")),
            (Op::Lb, Some("rt")),
            (Op::Addi, Some("rt")),
            (Op::Ori, Some("rt")),
            (Op::Lui, Some("rt")),
            (Op::Add, Some("rd")),
            (Op::Sll, Some("rd")),
            (Op::Mfhi, Some("rd")),
            (Op::Jalr, Some("rd")),
            (Op::Sw, None),
            (Op::Beq, None),
            (Op::J, None),
            (Op::Jal, None),
            (Op::Jr, None),
            (Op::Mult, None),
            (Op::Syscall, None),
            (Op::AddD, Some("fd")),
            (Op::Lwc1, Some("ft")),
            (Op::Swc1, None),
            (Op::Mfc0, Some("rt")),
            (Op::Mtc0, Some("rd")),
            (Op::Mfc1, Some("rt")),
            (Op::Mtc1, Some("fs")),
            (Op::CEqS, None),
        ];
        for (op, want) in cases {
            assert_eq!(dest_field(op), want, "{op:?}");
        }
        // lw $a0, 0($sp): opcode on field, rt on hi_bg, offset.
        let f = fields(&op_of(0x8fa4_0000));
        let names: Vec<&str> = f.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["opcode", "rs", "rt", "offset"]);
        let tones: Vec<FieldTone> = f.iter().map(|f| f.tone).collect();
        assert_eq!(tones, [FieldTone::Op, FieldTone::Plain, FieldTone::Dest, FieldTone::Plain]);
        assert_eq!((f[0].bits.as_str(), f[0].value.as_str()), ("100011", "lw"));
        assert_eq!((f[1].value.as_str(), f[2].value.as_str(), f[3].value.as_str()), ("$sp", "$a0", "0"));
        // add $t0, $t1, $t2: rd.
        let add = isa::encode(Op::Add, &isa::Fields { rd: 8, rs: 9, rt: 10, ..Default::default() });
        let f = fields(&op_of(add));
        assert_eq!(f.iter().find(|f| f.tone == FieldTone::Dest).map(|f| f.name.as_str()), Some("rd"));
    }

    #[test]
    fn the_info_box_texts() {
        assert_eq!(format_label(Format::I), "I-type (immediate)");
        assert_eq!(little_endian(0x8fa4_0000), "00 00 a4 8f");
        assert_eq!(means(Op::Lw, "lw $a0, 0($sp)").as_deref(), Some("$a0 \u{2190} memory[ $sp + 0 ]"));
        assert_eq!(means(Op::Add, "add $t0, $t1, $t2").as_deref(), Some("$t0 \u{2190} $t1 + $t2"));
        assert_eq!(board_operation("MEM8[{rs} + {imm}] = {rt}[7:0]"), "memory[ {rs} + {imm} ] \u{2190} {rt}[7:0]");
        assert_eq!(board_operation("a == b"), "a == b");
        assert_eq!(board_operation("MEM32[x"), "MEM32[x");
    }

    #[test]
    fn data_word_views() {
        let opts = DisasmOptions::default();
        let views = data_views(0xffff_ffff, DATA_BASE, &opts);
        let get = |k: &str| views.iter().find(|(key, _)| *key == k).map(|(_, v)| v.clone()).unwrap();
        assert_eq!(get("hex"), "0xffffffff");
        assert_eq!(get("signed int"), "-1");
        assert_eq!(get("unsigned"), "4,294,967,295");
        assert_eq!(get("float"), "NaN (quiet)");
        assert_eq!(get("ASCII"), "\u{ff}\u{ff}\u{ff}\u{ff}  (Latin-1 0xff \u{d7}4)");
        assert_eq!(get("as instruction"), "not a valid MIPS32 instruction");
        assert_eq!(float_view(0x7f80_0001), "NaN (signalling)");
        assert_eq!(float_view(0x3f80_0000), "1.0");
        assert_eq!(ascii_view(u32::from_le_bytes(*b"Hi!\n")), "Hi!.");
        let views = data_views(0x2408_0005, DATA_BASE, &opts);
        assert_eq!(views[5].1, "addiu $t0, $zero, 5");
    }

    #[test]
    fn data_labels_and_expansions() {
        let p = assembled(
            ".data\ninput_array_of_unsorted_student_scores: .word 1, 2, -1\nx: .word 7\n.text\nmain:\n    blt $t0, 0x12345678, main\n    la $a0, x\n",
        );
        assert_eq!(data_label(&p, DATA_BASE + 8).as_deref(), Some("input_array_\u{2026}[2]"));
        assert_eq!(data_label(&p, DATA_BASE + 12).as_deref(), Some("x"));
        assert_eq!(data_label(&p, DATA_BASE + 400), None);
        let index = longest_expansion(&p).expect("blt with a big immediate");
        let (lines, current) = expansion_lines(&p, index, &DisasmOptions::default());
        assert_eq!(lines[0], "blt $t0, 0x12345678, main   (line 6)");
        assert!(lines.len() >= 4 && lines[1].starts_with("\u{2192} lui $at, 0x1234"), "{lines:?}");
        assert_eq!(current, Some(1));
        assert_eq!(longest_expansion(&assembled("main:\n    la $a0, main\n")), None, "2 words is not long");
    }

    fn harness(src: &str) -> Harness {
        let program = assembled(src);
        let report = assemble_report(src, &AsmOptions::default());
        let build = crate::build_report::BuildReport::build(
            &report,
            report.program.clone().map(Arc::new),
            std::time::Duration::ZERO,
            0,
            "t.asm",
            std::time::SystemTime::now(),
            None,
        );
        let mut h = Harness::new(loaded_machine(program)).with_screen_size(500.0, 900.0);
        h.doc.last_build = Some(Arc::new(build));
        h
    }

    const SRC: &str =
        ".data\nwords: .word 1, -1\n.text\nmain:\n    la $a0, words\n    lw $a0, 0($sp)\n    li $v0, 10\n    syscall\n";

    #[test]
    fn shows_the_selected_code_word() {
        let mut h = harness(SRC);
        let mut panel = EncodingPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(NO_SELECTION), "{text}");
        h.nav.listing_selection = Some(ListingSelection { addr: TEXT_BASE + 8, kind: ListingKind::Code });
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "SELECTED IN LISTING \u{b7} 0x00400008",
            "lw $a0, 0($sp)",
            "source line 6",
            "0x8fa40000",
            "100011",
            "opcode",
            "offset",
            "31\u{2013}26",
            "I-type (immediate)",
            "memory[ $sp + 0 ]",
            "00 00 a4 8f",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("FROM A PSEUDO-INSTRUCTION"), "{text}");
        // A word of `la`: the expansion, with the selected word.
        h.nav.listing_selection = Some(ListingSelection { addr: TEXT_BASE + 4, kind: ListingKind::Code });
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        for expected in ["FROM A PSEUDO-INSTRUCTION", "la $a0, words   (line 5)", "lui $at, 0x1001", "ori $a0, $at"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        let pal = crate::theme::palette_ctx(&h.ctx);
        assert!(h.colored.iter().any(|(t, c)| t.contains("ori $a0") && *c == pal.ink), "{:?}", h.colored);
        assert!(h.colored.iter().any(|(t, c)| t.contains("lui $at") && *c == pal.body), "{:?}", h.colored);
        // The selection is read, not consumed.
        assert!(h.nav.listing_selection.is_some());
    }

    #[test]
    fn shows_the_selected_data_word() {
        let mut h = harness(SRC);
        let mut panel = EncodingPanel::new();
        h.nav.listing_selection = Some(ListingSelection { addr: DATA_BASE + 4, kind: ListingKind::Data });
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "SELECTED IN LISTING \u{b7} 0x10010004 \u{b7} DATA",
            ".word -1",
            "words[1] \u{b7} line 2",
            "data",
            "not an instruction",
            "signed int",
            "4,294,967,295",
            "NaN (quiet)",
            "not a valid MIPS32 instruction",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn failed_and_no_program_states() {
        let mut h = harness(SRC);
        let bad = assemble_report("main:\n    j nowhere\n", &AsmOptions::default());
        let build = crate::build_report::BuildReport::build(
            &bad,
            None,
            std::time::Duration::ZERO,
            1,
            "t.asm",
            std::time::SystemTime::now(),
            None,
        );
        h.doc.last_build = Some(Arc::new(build));
        h.nav.listing_selection = Some(ListingSelection { addr: TEXT_BASE, kind: ListingKind::Code });
        let mut panel = EncodingPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(FAILED_TITLE) && text.contains(FAILED_TEXT), "{text}");

        let mut h = Harness::new(loaded_machine(sample_program()));
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(NO_SELECTION), "{text}");
        // An address the program has no word for.
        h.nav.listing_selection = Some(ListingSelection { addr: TEXT_BASE + 4000, kind: ListingKind::Code });
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(NO_SELECTION), "{text}");
    }

    #[test]
    fn the_longest_expansion_shows_under_the_view() {
        let mut h = harness(".text\nmain:\n    blt $t0, 0x12345678, main\n    nop\n");
        let mut panel = EncodingPanel::new();
        let nop = TEXT_BASE + 4 * 4;
        h.nav.listing_selection = Some(ListingSelection { addr: nop, kind: ListingKind::Code });
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("LONGEST EXPANSIONS IN THIS FILE") && text.contains("(line 3)"), "{text}");
    }

    #[test]
    fn readable_in_three_themes() {
        use crate::panels::symbols::tests::{THEMES, assert_frame_readable, use_theme};
        for theme in THEMES {
            for sel in [
                ListingSelection { addr: TEXT_BASE + 4, kind: ListingKind::Code },
                ListingSelection { addr: DATA_BASE + 4, kind: ListingKind::Data },
            ] {
                let mut h = harness(SRC);
                use_theme(&h, theme);
                h.nav.listing_selection = Some(sel);
                let mut panel = EncodingPanel::new();
                h.frames(2, |ui, cx| panel.ui(ui, cx));
                assert_frame_readable(&mut h, |ui, cx| panel.ui(ui, cx));
            }
        }
        let _ = ThemeChoice::Light;
    }

    #[test]
    fn every_glyph_renders() {
        let h = Harness::new(loaded_machine(sample_program()));
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let strings = [
            NO_SELECTION,
            FAILED_TITLE,
            FAILED_TEXT,
            &DATA_NOTE.concat(),
            "SELECTED IN LISTING \u{b7} 0x00400068 \u{b7} DATA",
            "31\u{2013}26 \u{2192} lui $at \u{2190} memory[ ] input_array_\u{2026}[2] (Latin-1 0xff \u{d7}4) \u{ff}",
        ]
        .concat();
        let missing = text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, &strings);
        let painted: Vec<char> = missing.iter().copied().filter(|&c| wb::icons::glyph_icon(c).is_some()).collect();
        assert_eq!(missing, painted, "glyphs neither in the font nor painted");
        let mono = text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, &strings);
        for c in mono {
            assert!(wb::icons::glyph_icon(c).is_some() || !missing.contains(&c), "{c:?} is in neither font");
        }
    }
}
