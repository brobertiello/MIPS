//! Decoder playground (RC §7.4): decode a typed machine word, or assemble one
//! line of assembly in a scratch program and show the encoding of every word
//! it produces. Independent of the loaded program, so it works at any time.
//!
//! `DECODE` takes a word in hex, decimal or binary and an address (branch and
//! jump targets use it), shows the word in binary, the instruction with its
//! format and summary, and the field grid of the Inspector card. A word that
//! is no instruction gets the RI explanation, its opcode box in error and the
//! interpretation grid. `ASSEMBLE` lists the words of one line, each with a
//! `Decode this word above` button.

use super::analysis;
use super::card::{fields_of, invalid_fields};
use super::fields::card_fields;
use crate::format::{bin32, hex32, parse_address};
use crate::settings::Settings;
use crate::theme::Palette;
use crate::wb::button::small_button;
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::text::{self, Weight};
use crate::wb::{Icon, TypeRole, icons, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, FontId, Rect, Sense, Stroke, StrokeKind, UiBuilder, pos2, vec2};
use mips_core::isa::{self, DisasmOptions};
use mips_core::layout::TEXT_BASE;
use mips_core::program::{Diagnostic, Program};
use mips_core::{AsmOptions, assemble, docs};
use std::collections::BTreeSet;

/// Label defined at the start of the scratch program so that branches and
/// jumps in the typed line have a target to refer to.
const SCRATCH_LABEL: &str = "main";

/// The playground fields' height (board px).
const FIELD_PX: f32 = 24.0;

/// What the Word field accepts (its caption when the word is no instruction).
pub const WORD_HINT: &str = "hex, decimal or binary · up to 32 bits";

/// Parse a machine word typed by the user. Spaces and underscores between
/// digits are ignored. `0x` / `0b` prefixes choose hex / binary; exactly 32
/// binary digits are binary and exactly 8 hex digits are hex (`012A4020`);
/// other all-digit text is decimal (`-1` too); other hex digits (`c`,
/// `fc00`) are hex. More than 32 bits gives `Only 32 bits fit — that’s {n}.
/// Did you mean {low 32 bits}?`.
pub fn parse_word(input: &str) -> Result<u32, String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace() && *c != '_').collect();
    if cleaned.is_empty() {
        return Err("Type a 32-bit machine word, for example 0x012a4020.".to_string());
    }
    let lower = cleaned.to_ascii_lowercase();
    if let Some(bits) = lower.strip_prefix("0b") {
        return parse_digits(bits, 2, input);
    }
    if let Some(hex) = lower.strip_prefix("0x") {
        return parse_digits(hex, 16, input);
    }
    if lower.len() == 32 && lower.chars().all(|c| c == '0' || c == '1') {
        return parse_digits(&lower, 2, input);
    }
    if lower.len() == 8 && lower.chars().all(|c| c.is_ascii_hexdigit()) {
        return parse_digits(&lower, 16, input);
    }
    let (neg, digits) = match lower.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, lower.as_str()),
    };
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        return parse_decimal(digits, neg, input);
    }
    parse_digits(&lower, 16, input)
}

/// The message for a value of more than 32 bits.
fn too_long(value: u128) -> String {
    let bits = 128 - value.leading_zeros();
    format!("Only 32 bits fit — that’s {bits}. Did you mean {}?", hex32(value as u32))
}

fn parse_digits(digits: &str, radix: u32, input: &str) -> Result<u32, String> {
    let kind = if radix == 2 { "binary" } else { "hexadecimal" };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(format!("\"{}\" is not a {kind} number.", input.trim()));
    }
    let significant = digits.trim_start_matches('0');
    let per_digit = if radix == 2 { 1 } else { 4 };
    if significant.len() * per_digit > 128 {
        return Err(format!("\"{}\" is far more than 32 bits.", input.trim()));
    }
    let value = u128::from_str_radix(if significant.is_empty() { "0" } else { significant }, radix)
        .map_err(|_| format!("\"{}\" is not a {kind} number.", input.trim()))?;
    u32::try_from(value).map_err(|_| too_long(value))
}

/// A decimal word: 0 to 4,294,967,295, or -2,147,483,648 to -1 (two's complement).
fn parse_decimal(digits: &str, neg: bool, input: &str) -> Result<u32, String> {
    if digits.len() > 38 {
        return Err(format!("\"{}\" is far more than 32 bits.", input.trim()));
    }
    let value: u128 = digits.parse().map_err(|_| format!("\"{}\" is not a decimal number.", input.trim()))?;
    if neg {
        if value > 1 << 31 {
            return Err(format!("{} does not fit in 32 bits (the smallest is -2147483648).", input.trim()));
        }
        Ok((value as i64).wrapping_neg() as u32)
    } else {
        u32::try_from(value).map_err(|_| too_long(value))
    }
}

/// The labels defined at the start of `line` (`a: b: addi ...` → `["a", "b"]`).
fn leading_labels(line: &str) -> Vec<&str> {
    let mut labels = Vec::new();
    let mut rest = line.trim_start();
    while let Some(colon) = rest.find(':') {
        let name = rest[..colon].trim_end();
        let is_ident = !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$'));
        if !is_ident {
            break;
        }
        labels.push(name);
        rest = rest[colon + 1..].trim_start();
    }
    labels
}

/// Wrap one line of assembly into a scratch program: `.text` on line 1 and
/// `main: <line>` on line 2 (no `main:` prefix if the line defines `main`
/// itself). Returns the source and how many columns the prefix added.
pub fn wrap_line(line: &str) -> (String, u32) {
    let prefix =
        if leading_labels(line).contains(&SCRATCH_LABEL) { String::new() } else { format!("{SCRATCH_LABEL}: ") };
    (format!(".text\n{prefix}{line}\n"), prefix.len() as u32)
}

/// A diagnostic for the typed line, with the column adjusted for the prefix
/// [`wrap_line`] added.
pub fn describe_diagnostic(d: &Diagnostic, prefix_len: u32) -> String {
    match d.column {
        Some(col) if d.loc.line == 2 && col > prefix_len => format!("column {}: {}", col - prefix_len, d.message),
        _ => d.message.clone(),
    }
}

/// Result of assembling the typed line.
pub enum AsmOutcome {
    /// Nothing typed.
    Empty,
    /// Assembled; the scratch program holds the words.
    Assembled(Box<Program>),
    /// Errors, already described for display.
    Errors(Vec<String>),
}

/// Assemble one line with the given assembler options.
pub fn assemble_line(line: &str, allow_pseudo: bool, delay_slots: bool) -> AsmOutcome {
    let line = line.lines().next().unwrap_or("").trim_end();
    if line.trim().is_empty() {
        return AsmOutcome::Empty;
    }
    let (source, prefix_len) = wrap_line(line);
    let opts = AsmOptions { allow_pseudo, delay_slots, file_name: "playground.asm".to_string(), base_dir: None };
    match assemble(&source, &opts) {
        Ok(program) => AsmOutcome::Assembled(Box::new(program)),
        Err(diagnostics) => {
            let errors: Vec<&Diagnostic> = diagnostics.iter().filter(|d| d.is_error()).collect();
            let shown = if errors.is_empty() { diagnostics.iter().collect() } else { errors };
            AsmOutcome::Errors(shown.into_iter().map(|d| describe_diagnostic(d, prefix_len)).collect())
        }
    }
}

/// Inputs that determine the assembled result (to avoid re-assembling every frame).
#[derive(Clone, PartialEq, Eq)]
struct AsmKey {
    line: String,
    allow_pseudo: bool,
    delay_slots: bool,
}

/// State of the playground.
pub struct Playground {
    pub(super) hex_input: String,
    pub(super) addr_input: String,
    pub(super) asm_input: String,
    cache: Option<(AsmKey, AsmOutcome)>,
    /// The assembled words opened with ▸.
    open: BTreeSet<usize>,
}

impl Default for Playground {
    fn default() -> Self {
        Self {
            hex_input: "0x012a4020".to_string(),
            addr_input: String::new(),
            asm_input: "addi $t0, $t0, 1".to_string(),
            cache: None,
            open: BTreeSet::new(),
        }
    }
}

/// Lay out runs on one line cut to `width`.
fn one_line(ui: &egui::Ui, runs: &[(&str, TextFormat)], width: f32) -> text::GlyphText {
    let mut wrap = TextWrapping::truncate_at_width(width.max(1.0));
    wrap.max_rows = 1;
    text::layout_glyphs(ui.ctx(), runs, wrap)
}

/// Allocate and paint one line of text; returns its response.
fn line(ui: &mut egui::Ui, runs: &[(&str, TextFormat)], width: f32, color: Color32) -> egui::Response {
    let laid = one_line(ui, runs, width);
    let (r, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), r.min, color);
    response
}

/// A text format at a board size in a role's family.
fn sized(ui: &egui::Ui, role: TypeRole, weight: Weight, px: f32, color: Color32) -> TextFormat {
    let font = text::font_weighted(ui, role, weight);
    let size = font.size * px / text::spec(role).mock_px;
    text::format_with(FontId::new(size, font.family), role, color)
}

/// `DECODE` / `ASSEMBLE`: Sans 700 11, +0.08 em, `label`, 62 px wide.
fn section_label(ui: &mut egui::Ui, label: &str, p: &Palette) {
    let width = crate::wb::metrics::text_w(ui, 62.0, false);
    let mut format = sized(ui, TypeRole::SectionSmall, Weight::Bold, 11.0, p.label);
    format.line_height = None;
    let laid = one_line(ui, &[(label, format)], width);
    let h = ui.spacing().interact_size.y.max(laid.size().y);
    let (r, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    laid.paint(ui.painter(), pos2(r.left(), r.center().y - laid.size().y / 2.0), p.label);
}

/// The RI explanation box (RC §7.4): 2 px `error` border on `error_bg`, Body
/// 12.5/18 `error_ink`, a bold `Not a MIPS32 instruction.` lead.
pub fn ri_box(ui: &mut egui::Ui, explanation: &str) {
    let p = crate::theme::palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(10.0, 8.0) * s;
    let width = ui.available_width();
    let bold = text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, p.error_ink);
    let plain = text::format(ui, TypeRole::Body, p.error_ink);
    let rest = format!(" {explanation}");
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[("Not a MIPS32 instruction.", bold), (&rest, plain)],
        TextWrapping::wrap_at_width((width - 2.0 * pad.x - 4.0 * s).max(1.0)),
    );
    let (r, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y + 4.0 * s), Sense::hover());
    ui.painter().rect_filled(r, 0.0, p.error_bg);
    ui.painter().rect_stroke(r, 0.0, Stroke::new(2.0 * s, p.error), StrokeKind::Inside);
    laid.paint(ui.painter(), r.min + pad + vec2(2.0, 2.0) * s, p.error_ink);
}

/// The interpretation grid of a word that is no instruction: `signed int`,
/// `unsigned`, `float` and `ASCII` in two label/value column pairs.
pub fn interpretation_grid(ui: &mut egui::Ui, word: u32) {
    let p = crate::theme::palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let label_w = crate::wb::metrics::text_w(ui, 110.0, false);
    let value_w = ((width - 2.0 * label_w) / 2.0).max(1.0);
    let row_h = 22.0 * text::font(ui, TypeRole::Ui).size / 12.0;
    let items = analysis::interpretations(word);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 2.0 * row_h), Sense::hover());
    // Column order as on the board: signed / unsigned on the left, float / ASCII on the right.
    for (i, (label, value)) in items.iter().enumerate() {
        let (col, row) = (i / 2, i % 2);
        let x = rect.left() + col as f32 * (label_w + value_w);
        let y = rect.top() + row as f32 * row_h;
        let l = one_line(ui, &[(label, text::format(ui, TypeRole::Ui, p.muted))], label_w - 4.0 * s);
        l.paint(ui.painter(), pos2(x, y + (row_h - l.size().y) / 2.0), p.muted);
        let v = one_line(ui, &[(value, text::format(ui, TypeRole::CodeHint, p.ink))], value_w - 4.0 * s);
        v.paint(ui.painter(), pos2(x + label_w, y + (row_h - v.size().y) / 2.0), p.ink);
    }
}

impl Playground {
    pub fn ui(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing.y = 5.0 * s;
        self.decode_section(ui, settings, pal);
        ui.add_space(3.0 * s);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        crate::wb::table::dashed_rule(ui.painter(), r.center().y, r.x_range(), pal.dashed);
        self.assemble_section(ui, settings, pal);
    }

    fn decode_section(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        let s = metrics(ui).s;
        let addr = if self.addr_input.trim().is_empty() { Some(TEXT_BASE) } else { parse_address(&self.addr_input) };
        let parsed = (!self.hex_input.trim().is_empty()).then(|| parse_word(&self.hex_input));
        let decoded = match &parsed {
            Some(Ok(w)) => isa::decode(*w),
            _ => None,
        };
        let word_ok = !matches!(parsed, Some(Err(_)));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            section_label(ui, "DECODE", pal);
            ui.label(text::rich(ui, TypeRole::Ui, "Word").color(pal.ink));
            text_field_h(
                ui,
                Field {
                    text: &mut self.hex_input,
                    id_salt: egui::Id::new("playground_word"),
                    width: Some(crate::wb::metrics::text_w(ui, 104.0, true)),
                    hint: "0x012a4020",
                    state: if word_ok { FieldState::Normal } else { FieldState::Error },
                    role: TypeRole::CodeHint,
                },
                FIELD_PX,
            )
            .on_hover_text(
                "Hexadecimal (0x optional for 8 digits), 0b-prefixed binary, 32 binary digits, or a decimal \
                 number such as 12 or -1.",
            );
            ui.label(text::rich(ui, TypeRole::Ui, "at address").color(pal.ink));
            text_field_h(
                ui,
                Field {
                    text: &mut self.addr_input,
                    id_salt: egui::Id::new("playground_addr"),
                    width: Some(crate::wb::metrics::text_w(ui, 96.0, true)),
                    hint: "0x00400000",
                    state: if addr.is_some() { FieldState::Normal } else { FieldState::Error },
                    role: TypeRole::CodeHint,
                },
                FIELD_PX,
            )
            .on_hover_text(
                "Where the word is assumed to be stored. Branch and jump targets are computed \
                 from this address (default 0x00400000).",
            );
            let caption = if decoded.is_some() { "targets use this address" } else { WORD_HINT };
            let room = ui.available_width();
            line(ui, &[(caption, sized(ui, TypeRole::Micro, Weight::Regular, 11.0, pal.faint))], room, pal.faint);
        });

        let Some(addr) = addr else {
            ui.label(
                text::rich(ui, TypeRole::Ui, "The address is not a valid number (try 0x00400000).").color(pal.error),
            );
            return;
        };
        let word = match parsed {
            None => return,
            Some(Err(message)) => {
                ui.label(text::rich(ui, TypeRole::Ui, message).color(pal.error));
                return;
            }
            Some(Ok(word)) => word,
        };
        let width = ui.available_width();
        let bits = format!("{}  =  {}", hex32(word), bin32(word));
        line(ui, &[(&bits, text::format(ui, TypeRole::MonoSmall, pal.muted))], width, pal.muted);
        match decoded {
            None => {
                ri_box(ui, &analysis::ri_explanation(word));
                card_fields(ui, &invalid_fields(word));
                interpretation_grid(ui, word);
            }
            Some(instr) => {
                let opts = DisasmOptions { reg_names: settings.reg_names, ..Default::default() };
                let text = isa::disassemble(&instr, addr, &opts);
                instruction_summary(ui, &instr, &text, pal);
                card_fields(ui, &fields_of(&instr, false));
            }
        }
    }

    fn assemble_section(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        let s = metrics(ui).s;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            section_label(ui, "ASSEMBLE", pal);
            let caption = format!("{SCRATCH_LABEL} = {}", hex32(TEXT_BASE));
            let cap = one_line(ui, &[(&caption, sized(ui, TypeRole::Micro, Weight::Regular, 11.0, pal.faint))], 400.0);
            let width = (ui.available_width() - cap.size().x - 6.0 * s).max(60.0);
            text_field_h(
                ui,
                Field {
                    text: &mut self.asm_input,
                    id_salt: egui::Id::new("playground_asm"),
                    width: Some(width),
                    hint: "addi $t0, $t0, 1",
                    state: FieldState::Normal,
                    role: TypeRole::CodeHint,
                },
                FIELD_PX,
            )
            .on_hover_text(if settings.allow_pseudo {
                "Assemble one line: real instructions and pseudo-instructions (such as li, la, blt) are accepted. \
                 Branches and jumps may use the label main (address 0x00400000)."
            } else {
                "Assemble one line: pseudo-instructions are disabled in Settings, so only real instructions are \
                 accepted. Branches and jumps may use the label main (address 0x00400000)."
            });
            let (r, _) = ui.allocate_exact_size(cap.size(), Sense::hover());
            cap.paint(ui.painter(), r.min, pal.faint);
        });

        let key = AsmKey {
            line: self.asm_input.clone(),
            allow_pseudo: settings.allow_pseudo,
            delay_slots: settings.machine.delay_slots,
        };
        if self.cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let outcome = assemble_line(&key.line, key.allow_pseudo, key.delay_slots);
            self.cache = Some((key, outcome));
            self.open.clear();
        }
        let Some((_, outcome)) = &self.cache else { return };

        let mut decode_request = None;
        let mut toggle = None;
        match outcome {
            AsmOutcome::Empty => {}
            AsmOutcome::Errors(errors) => {
                for e in errors {
                    ui.label(text::rich(ui, TypeRole::Ui, e).color(pal.error));
                }
            }
            AsmOutcome::Assembled(program) if program.text.is_empty() => {
                ui.label(
                    text::rich(
                        ui,
                        TypeRole::Ui,
                        "This line produced no instruction words (it only defines a label or is a directive).",
                    )
                    .color(pal.muted),
                );
            }
            AsmOutcome::Assembled(program) => {
                let words = &program.text;
                if words.len() > 1 {
                    let note =
                        format!("Pseudo-instruction: the assembler expands it into {} real instructions.", words.len());
                    ui.label(text::rich(ui, TypeRole::Ui, note).color(pal.accent));
                } else if let Some(instr) = words.first().and_then(|e| isa::decode(e.word)) {
                    let (typed, _) = crate::panels::text_segment::model::split_mnemonic(words[0].source.trim_start());
                    if !instr.op.mnemonic().eq_ignore_ascii_case(typed) {
                        let note = format!(
                            "Pseudo-instruction: the assembler turns it into the real instruction {}.",
                            instr.op.mnemonic()
                        );
                        ui.label(text::rich(ui, TypeRole::Ui, note).color(pal.accent));
                    }
                }
                let lookup = |a: u32| program.label_at(a).map(str::to_string);
                let opts = DisasmOptions { reg_names: settings.reg_names, hex_imm: false, symbols: Some(&lookup) };
                for (k, entry) in words.iter().enumerate() {
                    let instr = isa::decode(entry.word);
                    let text = instr
                        .map(|i| isa::disassemble(&i, entry.addr, &opts))
                        .unwrap_or_else(|| "(not an instruction)".to_string());
                    let open = self.open.contains(&k);
                    let (clicked_row, decode) = word_row(ui, k, entry.addr, entry.word, &text, open, pal);
                    if clicked_row {
                        toggle = Some(k);
                    }
                    if decode {
                        decode_request = Some((entry.word, entry.addr));
                    }
                    if open {
                        ui.label(text::rich(ui, TypeRole::MonoSmall, bin32(entry.word)).color(pal.muted));
                        if let Some(instr) = instr {
                            instruction_summary(ui, &instr, &text, pal);
                            card_fields(ui, &fields_of(&instr, false));
                        }
                    }
                }
            }
        }
        if let Some(k) = toggle
            && !self.open.remove(&k)
        {
            self.open.insert(k);
        }
        if let Some((word, addr)) = decode_request {
            self.hex_input = hex32(word);
            self.addr_input = hex32(addr);
        }
    }
}

/// One assembled word (`14 86 86 1fr auto`, dashed top rule, Mono 11.5):
/// `▸ {addr} {word} {asm}` and `Decode this word above`. Returns whether the
/// row was clicked (open / close) and whether the button was.
fn word_row(ui: &mut egui::Ui, k: usize, addr: u32, word: u32, asm: &str, open: bool, pal: &Palette) -> (bool, bool) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let mono = text::format(ui, TypeRole::MonoSmall, pal.ink);
    let row_h = 20.0 * text::font(ui, TypeRole::MonoSmall).size / 11.5 + 2.0 * s;
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
    // The button first, at the right: the instruction text is cut where it starts.
    let button_area = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - ui.spacing().interact_size.y.min(row_h) / 2.0),
        vec2(width, row_h),
    );
    let button = ui
        .scope_builder(
            UiBuilder::new()
                .max_rect(button_area)
                .layout(egui::Layout::right_to_left(egui::Align::Min))
                .id_salt(("playground_decode_button", k)),
            |ui| {
                small_button(ui, "Decode this word above", true)
                    .on_hover_text("Copy this machine word into the decoder at the top.")
            },
        )
        .inner;
    let decode = button.clicked();
    let painter = ui.painter_at(rect);
    crate::wb::table::dashed_rule(&painter, rect.top() + 0.5, rect.x_range(), pal.cell_border);
    let gap = 4.0 * s;
    let col = |px: f32| crate::wb::metrics::text_w(ui, px, true);
    let caret = Rect::from_min_size(pos2(rect.left(), rect.top()), vec2(14.0 * s, row_h));
    let icon = if open { Icon::CaretDown } else { Icon::CaretRight };
    let side = 8.0 * s;
    icons::paint(&painter, Rect::from_center_size(caret.center(), vec2(side, side)), icon, pal.muted);
    let x0 = caret.right() + gap;
    let x1 = x0 + col(86.0) + gap;
    let x2 = x1 + col(86.0) + gap;
    let asm_w = (button.rect.left() - x2 - 2.0 * gap).max(20.0);
    let cell = |text: &str, x: f32, w: f32, color: Color32| {
        let format = TextFormat { color, ..mono.clone() };
        let laid = one_line(ui, &[(text, format)], w);
        laid.paint(&painter, pos2(x, rect.center().y - laid.size().y / 2.0), color);
    };
    cell(&hex32(addr), x0, col(86.0), pal.muted);
    cell(&hex32(word), x1, col(86.0), pal.ink);
    cell(asm, x2, asm_w, pal.accent);
    let clicked = response.clicked() && !decode;
    (clicked, decode)
}

/// The result line: the instruction (Mono 600 13 `accent`), its format and
/// category (`muted`) and its summary.
fn instruction_summary(ui: &mut egui::Ui, instr: &isa::Instr, text_: &str, pal: &Palette) {
    let s = metrics(ui).s;
    let info = instr.op.info();
    let kind = format!("   {} · {}   ", info.format.label(), info.category.label());
    let doc = docs::instr_doc(instr.op);
    let summary = if doc.op == instr.op { doc.summary } else { "" };
    let runs = [
        (
            text_,
            text::format_with(text::font_weighted(ui, TypeRole::Input, Weight::SemiBold), TypeRole::Input, pal.accent),
        ),
        (kind.as_str(), text::format(ui, TypeRole::Ui, pal.muted)),
        (summary, text::format(ui, TypeRole::Ui, pal.ink)),
    ];
    let width = ui.available_width();
    let laid = one_line(ui, &runs, width);
    let (r, response) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * s), Sense::hover());
    laid.paint(ui.painter(), pos2(r.left(), r.top() + s), pal.ink);
    if laid.galley.elided {
        response.on_hover_text(format!("{text_} · {} · {} · {summary}", info.format.label(), info.category.label()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::program::SourceLoc;

    #[test]
    fn parses_words() {
        assert_eq!(parse_word("0x012a4020"), Ok(0x012a_4020));
        assert_eq!(parse_word("012A4020"), Ok(0x012a_4020));
        assert_eq!(parse_word("  0X2008_0005 "), Ok(0x2008_0005));
        assert_eq!(parse_word("c"), Ok(0xc));
        assert_eq!(parse_word("0b1100"), Ok(0xc));
        assert_eq!(parse_word("0000 0001 0010 1010 0100 0000 0010 0000"), Ok(0x012a_4020));
        assert_eq!(parse_word("0x00000000012a4020"), Ok(0x012a_4020));
        assert!(parse_word("").is_err());
        assert!(parse_word("0x").is_err());
        assert!(parse_word("xyz").unwrap_err().contains("not a hexadecimal number"));
        assert_eq!(parse_word("0x123456789").unwrap_err(), "Only 32 bits fit — that’s 33. Did you mean 0x23456789?");
        assert_eq!(parse_word("0x1fc000000").unwrap_err(), "Only 32 bits fit — that’s 33. Did you mean 0xfc000000?");
        assert!(parse_word("0b2").is_err());
    }

    #[test]
    fn parses_decimal_words() {
        // An all-digit word is decimal unless it has exactly 8 digits (hex) or 32 bits (binary).
        assert_eq!(parse_word("12"), Ok(12));
        assert_eq!(parse_word("4294967295"), Ok(u32::MAX));
        assert_eq!(parse_word("-1"), Ok(u32::MAX));
        assert_eq!(parse_word("-2147483648"), Ok(0x8000_0000));
        assert_eq!(parse_word("00400000"), Ok(0x0040_0000), "8 digits read as hex");
        assert_eq!(parse_word("0x10"), Ok(16));
        assert_eq!(parse_word("4294967296").unwrap_err(), "Only 32 bits fit — that’s 33. Did you mean 0x00000000?");
        assert!(parse_word("-2147483649").unwrap_err().contains("does not fit"));
        assert_eq!(parse_word("0b1"), Ok(1));
        assert!(parse_word(&format!("0b{}", "1".repeat(40))).unwrap_err().starts_with("Only 32 bits fit — that’s 40."));
    }

    #[test]
    fn finds_leading_labels() {
        assert_eq!(leading_labels("addi $t0, $t0, 1"), Vec::<&str>::new());
        assert_eq!(leading_labels("loop: addi $t0, $t0, 1"), vec!["loop"]);
        assert_eq!(leading_labels("  a: b:nop"), vec!["a", "b"]);
        // A colon inside an operand is not a label definition.
        assert_eq!(leading_labels("li $t0, ':'"), Vec::<&str>::new());
    }

    #[test]
    fn wraps_lines() {
        assert_eq!(wrap_line("addi $t0, $t0, 1"), (".text\nmain: addi $t0, $t0, 1\n".to_string(), 6));
        assert_eq!(wrap_line("main: j main"), (".text\nmain: j main\n".to_string(), 0));
        assert_eq!(wrap_line("loop: b loop"), (".text\nmain: loop: b loop\n".to_string(), 6));
    }

    #[test]
    fn describes_diagnostics() {
        let d = Diagnostic::error(SourceLoc::new(0, 2), "unknown instruction").at_column(9);
        assert_eq!(describe_diagnostic(&d, 6), "column 3: unknown instruction");
        let d = Diagnostic::error(SourceLoc::new(0, 2), "operand out of range");
        assert_eq!(describe_diagnostic(&d, 6), "operand out of range");
        let d = Diagnostic::error(SourceLoc::new(0, 1), "something").at_column(2);
        assert_eq!(describe_diagnostic(&d, 6), "something");
    }

    #[test]
    fn empty_line_is_not_assembled() {
        assert!(matches!(assemble_line("", true, false), AsmOutcome::Empty));
        assert!(matches!(assemble_line("   ", true, false), AsmOutcome::Empty));
    }
}
