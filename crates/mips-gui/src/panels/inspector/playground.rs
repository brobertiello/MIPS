//! Decoder playground: decode a typed machine word, or assemble one line of
//! assembly in a scratch program and show the encoding of every word it
//! produces. Independent of the loaded program, so it works at any time.

use super::fields::encoding_view;
use crate::format::{bin32, hex32, parse_address};
use crate::settings::Settings;
use crate::theme::Palette;
use eframe::egui::{self, RichText};
use mips_core::isa::{self, DisasmOptions};
use mips_core::layout::TEXT_BASE;
use mips_core::program::{Diagnostic, Program};
use mips_core::{AsmOptions, assemble, docs};

/// Label defined at the start of the scratch program so that branches and
/// jumps in the typed line have a target to refer to.
const SCRATCH_LABEL: &str = "main";

/// Parse a machine word typed by the user: hexadecimal with or without `0x`
/// (`0x012a4020`, `012A4020`), `0b`-prefixed binary, or exactly 32 binary
/// digits. Spaces and underscores between digits are ignored.
pub(crate) fn parse_word(input: &str) -> Result<u32, String> {
    let cleaned: String = input.chars().filter(|c| !c.is_whitespace() && *c != '_').collect();
    if cleaned.is_empty() {
        return Err("Type a 32-bit machine word in hexadecimal, for example 0x012a4020.".to_string());
    }
    let lower = cleaned.to_ascii_lowercase();
    if let Some(bits) = lower.strip_prefix("0b") {
        return parse_digits(bits, 2, 32, input);
    }
    if lower.len() == 32 && lower.chars().all(|c| c == '0' || c == '1') {
        return parse_digits(&lower, 2, 32, input);
    }
    let digits = lower.strip_prefix("0x").unwrap_or(&lower);
    parse_digits(digits, 16, 8, input)
}

fn parse_digits(digits: &str, radix: u32, max_len: usize, input: &str) -> Result<u32, String> {
    let kind = if radix == 2 { "binary" } else { "hexadecimal" };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(format!("\"{}\" is not a {kind} number.", input.trim()));
    }
    let significant = digits.trim_start_matches('0');
    if significant.len() > max_len {
        return Err(format!("Too many digits: a 32-bit word has at most {max_len} {kind} digits."));
    }
    u32::from_str_radix(digits, radix).map_err(|_| format!("\"{}\" does not fit in 32 bits.", input.trim()))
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
pub(crate) fn wrap_line(line: &str) -> (String, u32) {
    let prefix =
        if leading_labels(line).contains(&SCRATCH_LABEL) { String::new() } else { format!("{SCRATCH_LABEL}: ") };
    (format!(".text\n{prefix}{line}\n"), prefix.len() as u32)
}

/// A diagnostic for the typed line, with the column adjusted for the prefix
/// [`wrap_line`] added.
pub(crate) fn describe_diagnostic(d: &Diagnostic, prefix_len: u32) -> String {
    match d.column {
        Some(col) if d.loc.line == 2 && col > prefix_len => format!("column {}: {}", col - prefix_len, d.message),
        _ => d.message.clone(),
    }
}

/// Result of assembling the typed line.
pub(crate) enum AsmOutcome {
    /// Nothing typed.
    Empty,
    /// Assembled; the scratch program holds the words.
    Assembled(Box<Program>),
    /// Errors, already described for display.
    Errors(Vec<String>),
}

/// Assemble one line with the given assembler options.
pub(crate) fn assemble_line(line: &str, allow_pseudo: bool, delay_slots: bool) -> AsmOutcome {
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
pub(crate) struct Playground {
    hex_input: String,
    addr_input: String,
    asm_input: String,
    cache: Option<(AsmKey, AsmOutcome)>,
}

impl Default for Playground {
    fn default() -> Self {
        Self {
            hex_input: "0x012a4020".to_string(),
            addr_input: String::new(),
            asm_input: "addi $t0, $t0, 1".to_string(),
            cache: None,
        }
    }
}

impl Playground {
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        self.decode_section(ui, settings, pal);
        ui.add_space(8.0);
        ui.separator();
        self.assemble_section(ui, settings, pal);
    }

    fn decode_section(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        ui.strong("Decode a machine word");
        ui.weak("Type a 32-bit word in hexadecimal to see which instruction it is and how its bits are split up.");
        ui.horizontal(|ui| {
            ui.label("Word");
            ui.add(
                egui::TextEdit::singleline(&mut self.hex_input)
                    .id_salt("playground_word")
                    .hint_text("0x012a4020")
                    .font(egui::TextStyle::Monospace)
                    .desired_width(150.0),
            )
            .on_hover_text("Hexadecimal (0x optional), 0b-prefixed binary, or 32 binary digits.");
            ui.label("at address");
            ui.add(
                egui::TextEdit::singleline(&mut self.addr_input)
                    .id_salt("playground_addr")
                    .hint_text(hex32(TEXT_BASE))
                    .font(egui::TextStyle::Monospace)
                    .desired_width(110.0),
            )
            .on_hover_text(
                "Where the word is assumed to be stored. Branch and jump targets are computed \
                 from this address (default 0x00400000).",
            );
        });

        let addr = if self.addr_input.trim().is_empty() { Some(TEXT_BASE) } else { parse_address(&self.addr_input) };
        let Some(addr) = addr else {
            ui.colored_label(pal.error, "The address is not a valid number (try 0x00400000).");
            return;
        };
        if self.hex_input.trim().is_empty() {
            return;
        }
        let word = match parse_word(&self.hex_input) {
            Ok(word) => word,
            Err(message) => {
                ui.colored_label(pal.error, message);
                return;
            }
        };
        ui.label(RichText::new(format!("{}  =  {}", hex32(word), bin32(word))).monospace());
        match isa::decode(word) {
            None => {
                ui.colored_label(
                    pal.warning,
                    format!(
                        "{} is not a valid MIPS32 instruction: executing it would raise a \
                         Reserved Instruction exception.",
                        hex32(word)
                    ),
                );
            }
            Some(instr) => {
                let opts = DisasmOptions { reg_names: settings.reg_names, ..Default::default() };
                let text = isa::disassemble(&instr, addr, &opts);
                instruction_summary(ui, &instr, &text, pal);
                encoding_view(ui, &instr, pal, "playground_decode");
            }
        }
    }

    fn assemble_section(&mut self, ui: &mut egui::Ui, settings: &Settings, pal: &Palette) {
        ui.strong("Assemble one line");
        ui.weak(format!(
            "Type one line of assembly to see the machine code it becomes. Branches and jumps may use \
             the label {SCRATCH_LABEL} (address 0x00400000) as their target."
        ));
        ui.add(
            egui::TextEdit::singleline(&mut self.asm_input)
                .id_salt("playground_asm")
                .hint_text("addi $t0, $t0, 1")
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY),
        )
        .on_hover_text(if settings.allow_pseudo {
            "Real instructions and pseudo-instructions (such as li, la, blt) are accepted."
        } else {
            "Pseudo-instructions are disabled in Settings, so only real instructions are accepted."
        });

        let key = AsmKey {
            line: self.asm_input.clone(),
            allow_pseudo: settings.allow_pseudo,
            delay_slots: settings.machine.delay_slots,
        };
        if self.cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let outcome = assemble_line(&key.line, key.allow_pseudo, key.delay_slots);
            self.cache = Some((key, outcome));
        }
        let Some((_, outcome)) = &self.cache else { return };

        let mut decode_request = None;
        match outcome {
            AsmOutcome::Empty => {}
            AsmOutcome::Errors(errors) => {
                for e in errors {
                    ui.colored_label(pal.error, e);
                }
            }
            AsmOutcome::Assembled(program) if program.text.is_empty() => {
                ui.weak("This line produced no instruction words (it only defines a label or is a directive).");
            }
            AsmOutcome::Assembled(program) => {
                let words = &program.text;
                if words.len() > 1 {
                    ui.colored_label(
                        pal.info,
                        format!("Pseudo-instruction: the assembler expands it into {} real instructions.", words.len()),
                    );
                } else if let Some(instr) = words.first().and_then(|e| isa::decode(e.word)) {
                    let (typed, _) = crate::panels::text_segment::model::split_mnemonic(words[0].source.trim_start());
                    if !instr.op.mnemonic().eq_ignore_ascii_case(typed) {
                        ui.colored_label(
                            pal.info,
                            format!(
                                "Pseudo-instruction: the assembler turns it into the real instruction {}.",
                                instr.op.mnemonic()
                            ),
                        );
                    }
                }
                let lookup = |a: u32| program.label_at(a).map(str::to_string);
                let opts = DisasmOptions { reg_names: settings.reg_names, hex_imm: false, symbols: Some(&lookup) };
                for (k, entry) in words.iter().enumerate() {
                    let instr = isa::decode(entry.word);
                    let text = instr
                        .map(|i| isa::disassemble(&i, entry.addr, &opts))
                        .unwrap_or_else(|| "(not an instruction)".to_string());
                    let title = format!("{}   {}   {text}", hex32(entry.addr), hex32(entry.word));
                    egui::CollapsingHeader::new(RichText::new(title).monospace())
                        .id_salt(("playground_word", k))
                        .default_open(words.len() <= 2)
                        .show(ui, |ui| {
                            ui.label(RichText::new(bin32(entry.word)).monospace());
                            if let Some(instr) = instr {
                                instruction_summary(ui, &instr, &text, pal);
                                encoding_view(ui, &instr, pal, ("playground_asm", k));
                            }
                            if ui
                                .small_button("Decode this word above")
                                .on_hover_text("Copy this machine word into the decoder at the top.")
                                .clicked()
                            {
                                decode_request = Some((entry.word, entry.addr));
                            }
                        });
                }
            }
        }
        if let Some((word, addr)) = decode_request {
            self.hex_input = hex32(word);
            self.addr_input = hex32(addr);
        }
    }
}

/// Disassembly, format and one-line summary of a decoded instruction.
fn instruction_summary(ui: &mut egui::Ui, instr: &isa::Instr, text: &str, pal: &Palette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(text).monospace().strong().color(pal.syn_instruction));
        let info = instr.op.info();
        ui.weak(format!("{} · {}", info.format.label(), info.category.label()));
    });
    let doc = docs::instr_doc(instr.op);
    if doc.op == instr.op && !doc.summary.is_empty() {
        ui.label(doc.summary);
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
        assert!(parse_word("0x123456789").unwrap_err().contains("at most 8"));
        assert!(parse_word("0b2").is_err());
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
