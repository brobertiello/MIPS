//! Detail pages of the reference browser. Every function draws one page
//! and reports what a click on it asks for ([`Go`]): another page, or (a
//! topic's action row) one of the bundled examples.
//!
//! Topic pages follow WinReference (WN §11): the H1 title, the markdown body
//! ([`markdown::render`]) and an action row with `Open the example: {title}`
//! when the topic maps to an example ([`TOPIC_EXAMPLES`]) and
//! `Next: {topic} ›`.

use super::index::{
    Group, Page, RefIndex, RegKind, RegRef, exception_causes, exception_doc, instr_doc, pseudo_forms, reg_ref,
};
use super::isa_info::{
    behaviour_tags, encoding_template, grouped_bits, operand_notes, readable_operation, sample_assembly, sample_instr,
    syntax_forms,
};
use super::markdown::{self, InlineStyle};
use super::widgets::{asm_line, font_px, paint_laid, screen_code, section};
use crate::examples::EXAMPLES;
use crate::format::{double_text, float_text, hex32};
use crate::theme::{Palette, palette};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Layout, RichText, Sense, TextWrapMode, Ui};
use mips_core::docs;
use mips_core::isa::registers::cp0_name;
use mips_core::isa::{Format, Op, field_layout};
use mips_core::{ExceptionCause, Machine, Status};

/// Width of the key column in key/value rows.
const KEY_WIDTH: f32 = 96.0;

/// Width of the operand column in the operand list.
const OPERAND_WIDTH: f32 = 64.0;

/// What a click on a page asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// Open this page.
    Page(Page),
    /// Open this example (index into `examples::EXAMPLES`), through the
    /// unsaved-changes prompt.
    Example(usize),
}

/// The example each topic opens with `Open the example: {title}` (WN §11):
/// topic id (`mips_core::docs::topics`) → example file name
/// (`examples::EXAMPLES`). Topics not listed have no example.
pub const TOPIC_EXAMPLES: [(&str, &str); 15] = [
    ("getting-started", "hello.asm"),
    ("program-structure", "hello.asm"),
    ("registers-and-conventions", "functions.asm"),
    ("number-representation", "bit_ops.asm"),
    ("pseudo-instructions", "arithmetic.asm"),
    ("branches-and-loops", "loops.asm"),
    ("arrays-and-strings", "arrays.asm"),
    ("functions-and-the-stack", "factorial.asm"),
    ("syscalls-and-io", "read_input.asm"),
    ("floating-point", "floating_point.asm"),
    ("macros-and-eqv", "macros.asm"),
    ("exceptions-and-interrupts", "exception_handler.asm"),
    ("memory-mapped-io", "keyboard_echo.asm"),
    ("pipelining", "pipeline_hazards.asm"),
    ("delay-slots", "delay_slots.asm"),
];

/// The example a topic opens (index into `examples::EXAMPLES`).
pub fn topic_example(topic_id: &str) -> Option<usize> {
    let file = TOPIC_EXAMPLES.iter().find(|(id, _)| *id == topic_id)?.1;
    EXAMPLES.iter().position(|e| e.file_name == file)
}

/// The primary action's text: `Open the example: {title}`.
pub fn example_label(example: usize) -> String {
    format!("Open the example: {}", EXAMPLES[example].title)
}

/// The secondary action's text: `Next: {title} ›`.
pub fn next_label(title: &str) -> String {
    format!("Next: {title} \u{203a}")
}

/// Draw `page`; returns what a click asked for.
pub fn show(ui: &mut Ui, page: &Page, index: &RefIndex, machine: &Machine) -> Option<Go> {
    // Words, links and chips side by side keep a gap (rows of mixed text).
    ui.spacing_mut().item_spacing.x = WORD_GAP * metrics(ui).s;
    let mut go = None;
    let mut example = None;
    match page {
        Page::Home => home(ui, index, &mut go),
        Page::Topic(i) => topic(ui, *i, &mut go, &mut example),
        Page::Instruction(op) => instruction(ui, *op, index, &mut go),
        Page::Pseudo(m) => pseudo(ui, m, &mut go),
        Page::Directive(name) => directive(ui, name),
        Page::Syscall(n) => syscall(ui, *n, &mut go),
        Page::Register(i) => register(ui, *i, index, machine, &mut go),
        Page::Exception(code) => exception(ui, *code, &mut go),
    }
    example.map(Go::Example).or(go.map(Go::Page))
}

// ------------------------------------------------------------------ helpers

/// The role of the page's running text (WN §11: content `body_lg` 14/22).
const BODY: TypeRole = TypeRole::BodyLarge;
/// The gap between the items of a row (board px, × chrome scale).
const WORD_GAP: f32 = 5.0;
/// The role of small notes, chips and table headings.
const SMALL: TypeRole = TypeRole::Caption;

/// Page text in the body role.
fn body(ui: &Ui, text: impl Into<String>) -> RichText {
    text::rich(ui, BODY, text)
}

/// Page text in the body role and `muted`.
fn muted(ui: &Ui, text: impl Into<String>) -> RichText {
    body(ui, text).color(palette(ui).muted)
}

/// Code values, registers and mnemonics: the body role set in Plex Mono at
/// its size, as the markdown's inline `code` (so mixed rows line up).
fn code(ui: &Ui, text: impl Into<String>) -> RichText {
    text::rich(ui, BODY, text).font(code_font(ui))
}

/// The mono font of [`code`].
fn code_font(ui: &Ui) -> egui::FontId {
    font_px(ui, true, Weight::Regular, text::spec(BODY).mock_px)
}

/// A summary line: body text in `ink` (egui's strong text).
fn strong(ui: &Ui, text: impl Into<String>) -> RichText {
    body(ui, text).color(palette(ui).ink)
}

/// The page title: H1 (Sans 700 26/32) in `ink`; mnemonics and names in
/// Plex Mono 600 at the same size.
fn title(ui: &mut Ui, text: &str, code: bool) {
    let p = palette(ui);
    let laid = if code {
        let font = font_px(ui, true, Weight::SemiBold, 26.0);
        let format = text::format_with(font, TypeRole::H1, p.ink);
        text::layout_glyphs(ui.ctx(), &[(text, format)], text::ui_wrapping(ui))
    } else {
        text::glyph_text(ui, TypeRole::H1, text, p.ink, text::ui_wrapping(ui))
    };
    paint_laid(ui, &laid);
}

/// A paragraph of inline markdown (docs strings may contain `code`/**bold**).
fn para(ui: &mut Ui, text: &str) {
    let s = metrics(ui).s;
    let style = InlineStyle::page(ui);
    for (n, p) in text.split("\n\n").enumerate() {
        if n > 0 {
            ui.add_space(4.0 * s);
        }
        let laid = markdown::inline_text(ui, p.trim(), style, TextWrapping::wrap_at_width(ui.available_width()));
        paint_laid(ui, &laid);
    }
}

/// A row with a fixed-width key column and a wrapping value column.
fn row(ui: &mut Ui, width: f32, key: RichText, value: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let size = egui::vec2(width, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Min), |ui| {
            ui.set_min_width(width);
            ui.label(key);
        });
        ui.vertical(value);
    });
}

/// A key/value row with a muted key.
fn kv(ui: &mut Ui, key: &str, value: impl FnOnce(&mut Ui)) {
    let muted = palette(ui).muted;
    row(ui, KEY_WIDTH, body(ui, key).color(muted), value);
}

fn kv_text(ui: &mut Ui, key: &str, value: &str) {
    kv(ui, key, |ui| para(ui, value));
}

/// A small rounded tag with a tooltip.
fn chip(ui: &mut Ui, text: &str, tooltip: &str, color: egui::Color32) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, color))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(6, 1))
        .show(ui, |ui| {
            ui.label(text::rich(ui, SMALL, text).color(color));
        })
        .response
        .on_hover_text(tooltip);
}

/// A link to another page.
fn link(ui: &mut Ui, text: RichText, target: Page, go: &mut Option<Page>) -> egui::Response {
    let resp = ui.link(text);
    if resp.clicked() {
        *go = Some(target);
    }
    resp
}

fn mono_link(ui: &mut Ui, text: &str, target: Page, go: &mut Option<Page>) {
    let text = code(ui, text);
    link(ui, text, target, go);
}

fn topic_link(ui: &mut Ui, id: &str, label: &str, go: &mut Option<Page>) {
    if let Some(i) = docs::topics().iter().position(|t| t.id == id) {
        ui.horizontal_wrapped(|ui| {
            ui.label(muted(ui, "Learn more:"));
            let title = body(ui, docs::topics()[i].title);
            link(ui, title, Page::Topic(i), go).on_hover_text(label.to_string());
        });
    }
}

fn undocumented(ui: &mut Ui, what: &str) {
    ui.label(muted(ui, format!("No detailed documentation is available for this {what}.")));
}

fn format_tooltip(f: Format) -> &'static str {
    match f {
        Format::R => "Register format: op | rs | rt | rd | shamt | funct. Operands are registers.",
        Format::I => {
            "Immediate format: op | rs | rt | 16-bit immediate. Used for constants, loads/stores and branches."
        }
        Format::J => "Jump format: op | 26-bit target address (in words).",
        Format::FR => "Floating-point register format: op | fmt | ft | fs | fd | funct.",
        Format::FI => "Floating-point branch format: op | fmt | cc | offset.",
        Format::Cop => "Coprocessor format: moves between the CPU and a coprocessor, or coprocessor control.",
    }
}

// ------------------------------------------------------------------ home

fn home(ui: &mut Ui, index: &RefIndex, go: &mut Option<Page>) {
    let pal = palette(ui);
    title(ui, "MIPS Reference", false);
    para(
        ui,
        "Look up any instruction, pseudo-instruction, directive, syscall, register or exception. \
         Type in the search box (try `add`, `print`, `$sp` or `overflow`) or browse the groups on the left.",
    );
    let topics = docs::topics();
    if !topics.is_empty() {
        section(ui, "Start here");
        for (i, t) in topics.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(code(ui, format!("{:>2}.", i + 1)).color(pal.muted));
                let title = body(ui, t.title);
                link(ui, title, Page::Topic(i), go);
            });
        }
    }
    section(ui, "What's inside");
    for g in Group::ALL {
        let n = index.entries.iter().filter(|e| e.group == g).count();
        if n > 0 {
            ui.horizontal(|ui| {
                ui.label(code(ui, format!("{n:>4}")).color(pal.muted));
                ui.label(body(ui, g.title())).on_hover_text(g.tooltip());
            });
        }
    }
    section(ui, "Tips");
    for tip in [
        "Every instruction page shows its syntax, what each operand means, and its binary encoding.",
        "Copy buttons put examples on the clipboard so you can paste them into the editor.",
        "Back and Forward (top left) retrace your steps through the reference.",
    ] {
        ui.horizontal_top(|ui| {
            ui.label(body(ui, "•"));
            ui.add(egui::Label::new(body(ui, tip)).wrap_mode(TextWrapMode::Wrap));
        });
    }
}

// ------------------------------------------------------------------ topic

fn topic(ui: &mut Ui, i: usize, go: &mut Option<Page>, example: &mut Option<usize>) {
    let topics = docs::topics();
    let Some(t) = topics.get(i) else {
        undocumented(ui, "topic");
        return;
    };
    let s = metrics(ui).s;
    ui.spacing_mut().item_spacing.y = 0.0;
    title(ui, t.title, false);
    ui.add_space(12.0 * s);
    markdown::render(ui, topic_body(t));
    let open = topic_example(t.id);
    let next = topics.get(i + 1);
    if open.is_none() && next.is_none() {
        return;
    }
    // The action row (gap 10, margin-top 4; buttons 7 × 14 padding around a
    // 22 px line: the 36 px header height).
    ui.add_space(16.0 * s);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0 * s;
        if let Some(e) = open {
            let label = example_label(e);
            let tip = format!("Opens a copy of {} in Write", EXAMPLES[e].file_name);
            let button = WbButton::new(&label).kind(ButtonKind::Accent).size(ButtonSize::Header).tooltip(&tip);
            if button.show(ui).clicked() {
                *example = Some(e);
            }
        }
        if let Some(next) = next {
            let label = next_label(next.title);
            if WbButton::new(&label).kind(ButtonKind::Secondary).size(ButtonSize::Header).show(ui).clicked() {
                *go = Some(Page::Topic(i + 1));
            }
        }
    });
}

/// A topic's body without a leading `# {title}` heading (the page shows the
/// title above it already).
pub fn topic_body(t: &docs::Topic) -> &'static str {
    let body = t.body.trim_start();
    match body.strip_prefix('#').map(str::trim_start) {
        Some(rest) if rest.starts_with(t.title) && !rest.starts_with('#') => {
            rest[t.title.len()..].split_once('\n').map_or("", |(_, b)| b)
        }
        _ => body,
    }
}

// ------------------------------------------------------------------ instruction

fn instruction(ui: &mut Ui, op: Op, index: &RefIndex, go: &mut Option<Page>) {
    let pal = palette(ui);
    let info = op.info();
    let doc = instr_doc(op);
    let nonempty = |s: &'static str| (!s.trim().is_empty()).then_some(s);

    ui.horizontal_wrapped(|ui| {
        title(ui, op.mnemonic(), true);
        ui.add_space(8.0);
        chip(ui, info.format.label(), format_tooltip(info.format), pal.accent);
        chip(ui, info.category.label(), "Instruction category", pal.muted);
    });
    if let Some(summary) = doc.and_then(|d| nonempty(d.summary)) {
        ui.label(strong(ui, summary));
    }
    let tags = behaviour_tags(op);
    if !tags.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (tag, tip) in tags {
                chip(ui, tag, tip, pal.warn);
            }
        });
    }

    section(ui, "Syntax");
    for form in syntax_forms(op) {
        ui.horizontal(|ui| {
            asm_line(ui, &form.text);
            if let Some(note) = form.note {
                ui.label(text::rich(ui, SMALL, format!("({note})")).color(pal.muted));
            }
        });
    }
    let notes = operand_notes(op);
    if !notes.is_empty() {
        ui.add_space(4.0);
        ui.label(muted(ui, "Operands"));
        ui.indent("operands", |ui| {
            for (operand, meaning) in notes {
                let key = code(ui, operand).color(pal.syn.reg);
                row(ui, OPERAND_WIDTH, key, |ui| para(ui, &meaning));
            }
        });
    }

    if let Some(d) = doc {
        if let Some(text) = nonempty(d.description) {
            section(ui, "Description");
            para(ui, text);
        }
        if let Some(text) = nonempty(d.operation) {
            section(ui, "Operation");
            screen_code(ui, &readable_operation(text), false);
        }
    }

    // Explains the syntax, operation and encoding notation used above and below.
    topic_link(ui, "reference-notation", "How to read the syntax, operation and encoding on this page", go);

    encoding(ui, op, &pal);

    if let Some(d) = doc {
        if let Some(text) = nonempty(d.example) {
            section(ui, "Example");
            screen_code(ui, text, true);
        }
        if let Some(text) = nonempty(d.notes) {
            section(ui, "Notes");
            para(ui, text);
        }
    }

    let mnemonic = op.mnemonic().to_string();
    if index.find(&Page::Pseudo(mnemonic.clone())).is_some() {
        section(ui, "Pseudo-instruction forms");
        ui.horizontal_wrapped(|ui| {
            ui.label(body(ui, "The assembler also accepts other operand forms of"));
            mono_link(ui, &mnemonic, Page::Pseudo(mnemonic.clone()), go);
            ui.label(body(ui, "and expands them into real instructions."));
        });
    }

    section(ui, &format!("Related: {}", info.category.label()));
    ui.horizontal_wrapped(|ui| {
        for other in Op::all().filter(|o| o.category() == info.category && *o != op) {
            let summary = instr_doc(other).map(|d| d.summary).filter(|s| !s.is_empty()).unwrap_or("");
            let text = code(ui, other.mnemonic());
            let resp = link(ui, text, Page::Instruction(other), go);
            if !summary.is_empty() {
                resp.on_hover_text(summary);
            }
        }
    });
}

/// The bit-field diagram, field table and sample encoding.
fn encoding(ui: &mut Ui, op: Op, pal: &Palette) {
    let fields = encoding_template(op);
    let Some(sample) = sample_instr(op) else { return };
    if fields.is_empty() {
        return;
    }
    section(ui, "Encoding");
    let color = |i: usize| pal.fields[i % pal.fields.len()];

    // Diagram: one box per field, width proportional to its bits.
    let small = text::font(ui, SMALL);
    let mono = code_font(ui);
    // Fill the page up to a comfortable width; on very narrow panes names
    // that do not fit are left to the tooltips.
    let width = ui.available_width().clamp(120.0, 720.0);
    let row = text::row_height(ui, SMALL);
    let box_h = ui.fonts_mut(|f| f.row_height(&mono)) * 2.0 + 6.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, row + box_h + 2.0), Sense::hover());
    let bit_w = rect.width() / 32.0;
    let painter = ui.painter_at(rect.expand(1.0));
    let text_color = ui.visuals().text_color();
    for (i, f) in fields.iter().enumerate() {
        let x0 = rect.left() + (31 - f.hi) as f32 * bit_w;
        let x1 = rect.left() + (32 - f.lo) as f32 * bit_w;
        let bits_label = if f.hi == f.lo { f.hi.to_string() } else { format!("{} {}", f.hi, f.lo) };
        let bits_job = painter.layout_no_wrap(bits_label, small.clone(), pal.muted);
        if bits_job.size().x <= x1 - x0 {
            painter.text(
                egui::pos2(x0 + 2.0, rect.top()),
                egui::Align2::LEFT_TOP,
                f.hi.to_string(),
                small.clone(),
                pal.muted,
            );
            if f.hi != f.lo {
                painter.text(
                    egui::pos2(x1 - 2.0, rect.top()),
                    egui::Align2::RIGHT_TOP,
                    f.lo.to_string(),
                    small.clone(),
                    pal.muted,
                );
            }
        }
        let b = egui::Rect::from_min_max(egui::pos2(x0, rect.top() + row + 1.0), egui::pos2(x1, rect.bottom()));
        let c = color(i);
        painter.rect(b.shrink(0.5), 2.0, c.gamma_multiply(0.18), egui::Stroke::new(1.0, c), egui::StrokeKind::Inside);
        let name_galley = painter.layout_no_wrap(f.name.to_string(), mono.clone(), c);
        if name_galley.size().x <= b.width() - 2.0 {
            painter.galley(egui::pos2(b.center().x - name_galley.size().x / 2.0, b.top() + 2.0), name_galley, c);
        }
        let value = f.fixed.clone().unwrap_or_else(|| "·".repeat(f.width() as usize));
        let value_galley = painter.layout_no_wrap(value, small.clone(), text_color);
        if value_galley.size().x <= b.width() - 2.0 {
            let y = b.bottom() - value_galley.size().y - 2.0;
            painter.galley(egui::pos2(b.center().x - value_galley.size().x / 2.0, y), value_galley, text_color);
        }
        let tip = match &f.fixed {
            Some(bits) => format!("{} (bits {}–{}): fixed {} {}", f.name, f.hi, f.lo, bits, f.meaning),
            None => format!("{} (bits {}–{}): {}", f.name, f.hi, f.lo, f.meaning),
        };
        ui.interact(b, ui.id().with(("enc-field", i)), Sense::hover()).on_hover_text(tip);
    }
    ui.add_space(4.0);

    egui::Grid::new(("encoding_fields", op)).num_columns(4).striped(true).spacing([14.0, 2.0]).show(ui, |ui| {
        for h in ["Field", "Bits", "Value", "Meaning"] {
            ui.label(text::rich(ui, SMALL, h).color(pal.muted));
        }
        ui.end_row();
        for (i, f) in fields.iter().enumerate() {
            ui.label(code(ui, f.name).color(color(i)));
            let bits = if f.hi == f.lo { format!("{}", f.hi) } else { format!("{}–{}", f.hi, f.lo) };
            ui.label(code(ui, bits));
            match &f.fixed {
                Some(v) => ui.label(code(ui, v)),
                None => ui.label(muted(ui, "operand").italics()),
            };
            ui.label(body(ui, &f.meaning));
            ui.end_row();
        }
    });

    ui.add_space(4.0);
    let asm = sample_assembly(&sample);
    ui.horizontal_wrapped(|ui| {
        ui.label(muted(ui, "Sample:"));
        asm_line(ui, &asm);
        ui.label(body(ui, "="));
        ui.label(code(ui, hex32(sample.word)).color(pal.ink));
    });
    // Binary, coloured per field.
    let mut job = LayoutJob::default();
    for (i, span) in field_layout(&sample).iter().enumerate() {
        if i > 0 {
            job.append(" ", 0.0, TextFormat::simple(mono.clone(), text_color));
        }
        job.append(&span.bits(), 0.0, TextFormat::simple(mono.clone(), color(i)));
    }
    ui.add(egui::Label::new(job).wrap_mode(TextWrapMode::Extend))
        .on_hover_text(format!("The sample's 32 bits, grouped by field: {}", grouped_bits(&sample)));
    let rendered = docs::render_operation(&sample, mips_core::layout::TEXT_BASE);
    if instr_doc(op).is_some_and(|d| !d.operation.is_empty()) && !rendered.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label(muted(ui, "For this sample:"));
            ui.label(code(ui, rendered));
        });
    }
}

// ------------------------------------------------------------------ pseudo

fn pseudo(ui: &mut Ui, mnemonic: &str, go: &mut Option<Page>) {
    title(ui, mnemonic, true);
    ui.label(muted(ui, "Pseudo-instruction: the assembler replaces it with one or more real instructions."));
    let forms = pseudo_forms(mnemonic);
    if forms.is_empty() {
        undocumented(ui, "pseudo-instruction");
    }
    for (n, d) in forms.iter().enumerate() {
        ui.add_space(6.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if forms.len() > 1 {
                    ui.label(muted(ui, format!("Form {}:", n + 1)));
                }
                asm_line(ui, d.syntax);
            });
            if !d.summary.is_empty() {
                para(ui, d.summary);
            }
            if !d.expansion.is_empty() {
                ui.label(muted(ui, "Expands to:"));
                screen_code(ui, d.expansion, true);
                let used = real_ops_in(d.expansion);
                if !used.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(muted(ui, "Uses:"));
                        for op in used {
                            mono_link(ui, op.mnemonic(), Page::Instruction(op), go);
                        }
                    });
                }
            }
            if !d.example.is_empty() {
                ui.label(muted(ui, "Example:"));
                screen_code(ui, d.example, true);
            }
        });
    }
    if let Some(op) = Op::from_mnemonic(mnemonic) {
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(body(ui, "There is also a real instruction"));
            mono_link(ui, op.mnemonic(), Page::Instruction(op), go);
            ui.label(body(ui, "with this name; the operands decide which one is meant."));
        });
    }
    topic_link(ui, "pseudo-instructions", "How the assembler expands pseudo-instructions", go);
}

/// The distinct real instructions named at the start of expansion lines.
fn real_ops_in(expansion: &str) -> Vec<Op> {
    let mut ops = Vec::new();
    for line in expansion.lines() {
        let word = line.trim().split(|c: char| c.is_whitespace()).next().unwrap_or("");
        if let Some(op) = Op::from_mnemonic(word)
            && !ops.contains(&op)
        {
            ops.push(op);
        }
    }
    ops
}

// ------------------------------------------------------------------ directive

fn directive(ui: &mut Ui, name: &str) {
    let doc = docs::directive_doc(name);
    title(ui, name, true);
    ui.label(muted(ui, "Assembler directive"));
    let Some(d) = doc else {
        undocumented(ui, "directive");
        return;
    };
    if !d.summary.is_empty() {
        ui.label(strong(ui, d.summary));
    }
    if !d.syntax.is_empty() {
        section(ui, "Syntax");
        asm_line(ui, d.syntax);
    }
    if !d.description.is_empty() {
        section(ui, "Description");
        para(ui, d.description);
    }
    if !d.example.is_empty() {
        section(ui, "Example");
        screen_code(ui, d.example, true);
    }
}

// ------------------------------------------------------------------ syscall

fn syscall(ui: &mut Ui, number: u32, go: &mut Option<Page>) {
    let pal = palette(ui);
    let Some(d) = docs::syscall_docs().iter().find(|d| d.number == number) else {
        title(ui, &format!("Syscall {number}"), false);
        let text = format!(
            "Service {number} is not documented. Using it makes the program stop with \
             \"invalid or unimplemented syscall service {number}\"."
        );
        ui.label(body(ui, text).color(pal.warn));
        return;
    };
    title(ui, &format!("Syscall {}: {}", d.number, d.name), false);
    if !d.summary.is_empty() {
        ui.label(strong(ui, d.summary));
    }
    ui.add_space(4.0);
    kv(ui, "Service", |ui| {
        ui.label(code(ui, format!("$v0 = {}", d.number)));
    });
    kv_text(ui, "Arguments", if d.arguments.is_empty() { "none" } else { d.arguments });
    kv_text(ui, "Results", if d.results.is_empty() { "none" } else { d.results });
    if !d.notes.is_empty() {
        kv_text(ui, "Notes", d.notes);
    }
    section(ui, "How to call it");
    let snippet = format!(
        "li   $v0, {}          # service {} ({})\n# ...put the arguments listed above in place...\nsyscall",
        d.number, d.number, d.name
    );
    screen_code(ui, &snippet, true);
    topic_link(ui, "syscalls-and-io", "Using syscalls for input and output", go);
}

// ------------------------------------------------------------------ register

fn register(ui: &mut Ui, i: usize, index: &RefIndex, machine: &Machine, go: &mut Option<Page>) {
    let Some(r) = index.registers.get(i) else {
        undocumented(ui, "register");
        return;
    };
    title(ui, &r.name, true);
    ui.label(muted(ui, format!("{} register", r.kind.title())));
    ui.add_space(4.0);
    let refr = reg_ref(r);
    match refr {
        RegRef::Gpr(_) | RegRef::Fprs(_) | RegRef::Cp0(_) => kv(ui, "Number", |ui| {
            let text = match r.kind {
                RegKind::Cp0 => format!("{} (coprocessor 0 register ${})", r.number, r.number),
                _ => r.number.to_string(),
            };
            ui.label(code(ui, text));
        }),
        _ => {}
    }
    kv_text(ui, "Use", if r.usage.is_empty() { "No description available." } else { r.usage });
    if let Some(preserved) = r.preserved {
        kv_text(
            ui,
            "Preserved",
            if preserved {
                "Yes (callee-saved): a function that changes it must save it first and restore it before returning."
            } else {
                "No (caller-saved): any function call may change it, so save it yourself if you need it afterwards."
            },
        );
    }

    section(ui, "Current value");
    if machine.status == Status::Idle {
        ui.label(muted(ui, "Assemble a program (F3) to see its value."));
    } else {
        let cpu = &machine.cpu;
        let word = |v: u32| format!("{}  ({} signed, {} unsigned)", hex32(v), v as i32, v);
        match &refr {
            RegRef::Gpr(n) => {
                ui.label(code(ui, word(cpu.reg(*n))));
            }
            RegRef::Hi => {
                ui.label(code(ui, word(cpu.hi)));
            }
            RegRef::Lo => {
                ui.label(code(ui, word(cpu.lo)));
            }
            RegRef::Pc => {
                ui.label(code(ui, hex32(cpu.pc)));
            }
            RegRef::Cp0(n) => {
                let name = cp0_name(*n);
                let label = if name.is_empty() {
                    hex32(cpu.cp0[*n & 31])
                } else {
                    format!("{name} = {}", hex32(cpu.cp0[*n & 31]))
                };
                ui.label(code(ui, label));
            }
            RegRef::Fprs(nums) => {
                for &n in nums {
                    let bits = cpu.fpr[n & 31];
                    let mut text = format!("$f{n:<2} = {}  float {}", hex32(bits), float_text(f32::from_bits(bits)));
                    if n % 2 == 0 && n < 31 {
                        text.push_str(&format!("  double ($f{n}/$f{}) {}", n + 1, double_text(cpu.f64(n))));
                    }
                    ui.label(code(ui, text));
                }
            }
            RegRef::Fcc => {
                let flags: Vec<String> = (0..8).map(|c| format!("{c}:{}", u8::from(cpu.fcc(c)))).collect();
                ui.label(code(ui, flags.join("  ")));
            }
            RegRef::Unknown => {
                ui.label(muted(ui, "Not shown for this entry."));
            }
        }
    }
    topic_link(ui, "registers-and-conventions", "Register names and calling conventions", go);
}

// ------------------------------------------------------------------ exception

/// How this simulator raises each exception, and which instructions do.
fn exception_sources(cause: ExceptionCause) -> (&'static str, Vec<Op>) {
    use ExceptionCause::*;
    match cause {
        Interrupt => (
            "A device asked for attention: the keyboard (a key arrived) or the display (ready for the next \
             character) with its interrupt-enable bit set. It is taken only when a kernel handler exists, \
             Status.IE = 1, Status.EXL = 0 and the line's mask bit in Status is set.",
            vec![],
        ),
        AddressLoad => (
            "A load from an address that is not a multiple of the access size, or from the reserved area \
             below 0x00400000; also fetching an instruction from a misaligned PC (e.g. `jr` to a bad address).",
            Op::all().filter(|o| o.is_load()).collect(),
        ),
        AddressStore => (
            "A store to a misaligned address, the reserved area, or the text segment (unless self-modifying \
             code is enabled in Settings).",
            Op::all().filter(|o| o.is_store()).collect(),
        ),
        BusInstruction | BusData | CoprocessorUnusable => ("Not raised by this simulator.", vec![]),
        Syscall => (
            "The `syscall` instruction. This simulator performs the service directly (as MARS does) \
             instead of vectoring to a handler.",
            vec![Op::Syscall],
        ),
        Breakpoint => (
            "The `break` instruction. The `div`/`rem` pseudo-instructions use it to stop on division by zero.",
            vec![Op::Break],
        ),
        ReservedInstruction => (
            "Executing a word that is not a supported instruction (for example data placed in .text with .word).",
            vec![],
        ),
        Overflow => (
            "Signed overflow in `add`, `addi` or `sub`. The unsigned versions (`addu`, `addiu`, `subu`) never trap.",
            vec![Op::Add, Op::Addi, Op::Sub],
        ),
        Trap => (
            "A trap instruction whose condition is true.",
            Op::all().filter(|o| o.category() == mips_core::isa::Category::Trap).collect(),
        ),
        FloatingPoint => ("Not raised: floating-point operations never trap in this simulator.", vec![]),
    }
}

fn exception(ui: &mut Ui, code: u32, go: &mut Option<Page>) {
    let pal = palette(ui);
    let Some(cause) = exception_causes().into_iter().find(|c| c.code() == code) else {
        undocumented(ui, "exception");
        return;
    };
    title(ui, &format!("Exception {code}: {}", cause.mnemonic()), false);
    ui.label(strong(ui, cause.description()));
    ui.add_space(4.0);
    kv(ui, "ExcCode", |ui| {
        ui.label(self::code(ui, format!("{code} (Cause bits 6–2 = {code:05b})")));
    });
    let doc = exception_doc(cause);
    let (raised_by, ops) = exception_sources(cause);
    kv_text(ui, "Raised by", doc.map(|d| d.description).filter(|t| !t.trim().is_empty()).unwrap_or(raised_by));
    if !ops.is_empty() {
        kv(ui, "Instructions", |ui| {
            ui.horizontal_wrapped(|ui| {
                for op in ops {
                    mono_link(ui, op.mnemonic(), Page::Instruction(op), go);
                }
            });
        });
    }
    if let Some(advice) = doc.map(|d| d.advice).filter(|t| !t.trim().is_empty()) {
        section(ui, "Tracking it down");
        para(ui, advice);
    }
    section(ui, "What happens");
    para(
        ui,
        "**With a kernel exception handler** (code assembled with `.ktext 0x80000180`): Cause.ExcCode is set \
         to the code above, EPC gets the address of the faulting instruction (Cause.BD marks a branch delay \
         slot), BadVAddr gets the bad address for address errors, Status.EXL is set and execution jumps to \
         0x80000180. The handler reads these with `mfc0` and returns with `eret`.",
    );
    ui.add_space(4.0);
    para(
        ui,
        "**Without a handler** the program stops with a runtime error such as \"Runtime exception at \
         0x00400010: arithmetic overflow\". Step back (F8) to see what led to it.",
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(muted(ui, "All causes:"));
        for c in exception_causes() {
            let text = self::code(ui, format!("{} {}", c.code(), c.mnemonic()));
            if c == cause {
                ui.label(text.color(pal.ink));
            } else {
                link(ui, text, Page::Exception(c.code()), go).on_hover_text(c.description());
            }
        }
    });
    topic_link(ui, "exceptions-and-interrupts", "Writing exception and interrupt handlers", go);
}
