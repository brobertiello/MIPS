//! A lightweight markdown renderer for the tutorial topics.
//!
//! Supported (what `docs::Topic::body` promises, plus a few forgiving
//! extras): `#`/`##`/`###` headings, blank-line separated paragraphs, `- `
//! (and `* `, `+ `, `1. `) list items with indentation, fenced code blocks
//! (with Copy), `inline code`, **bold** and `---` rules. Anything else is
//! shown as plain text.

use super::widgets::code_block;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, RichText, TextStyle, TextWrapMode, Ui};

/// A block-level element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// `#` = 1, `##` = 2, ...
    Heading {
        level: u8,
        text: String,
    },
    /// Lines joined with single spaces.
    Paragraph(String),
    List(Vec<ListItem>),
    /// A fenced code block; `lang` is the word after the opening fence.
    Code {
        lang: String,
        code: String,
    },
    /// A horizontal rule (`---`).
    Rule,
}

/// One list item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    /// Nesting depth from indentation (two spaces per level).
    pub level: u8,
    /// `Some(n)` for numbered items (`n.`), `None` for bullets.
    pub number: Option<u32>,
    pub text: String,
}

/// A run of inline text with one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub code: bool,
}

/// `(indent, number, text)` if `line` is a list item.
fn list_item(line: &str) -> Option<(usize, Option<u32>, &str)> {
    let indent = line.len() - line.trim_start().len();
    let t = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(marker) {
            return Some((indent, None, rest.trim()));
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let rest = &t[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((indent, t[..digits].parse().ok(), rest.trim()));
        }
    }
    None
}

/// `(level, text)` if `line` is an ATX heading.
fn heading(line: &str) -> Option<(u8, &str)> {
    let t = line.trim_start();
    let hashes = t.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &t[hashes..];
        if rest.is_empty() || rest.starts_with(' ') {
            return Some((hashes as u8, rest.trim().trim_end_matches('#').trim()));
        }
    }
    None
}

/// Split markdown source into blocks.
pub fn parse_blocks(src: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut items: Vec<ListItem> = Vec::new();
    let mut code: Option<(String, String)> = None;

    fn flush(blocks: &mut Vec<Block>, para: &mut Vec<&str>, items: &mut Vec<ListItem>) {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(para.join(" ")));
            para.clear();
        }
        if !items.is_empty() {
            blocks.push(Block::List(std::mem::take(items)));
        }
    }

    for raw in src.lines() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some((lang, body)) = &mut code {
            if line.trim_start().starts_with("```") {
                let body = body.trim_end_matches('\n').to_string();
                blocks.push(Block::Code { lang: std::mem::take(lang), code: body });
                code = None;
            } else {
                body.push_str(line);
                body.push('\n');
            }
            continue;
        }
        let trimmed = line.trim();
        if let Some(fence) = trimmed.strip_prefix("```") {
            flush(&mut blocks, &mut para, &mut items);
            code = Some((fence.trim().to_string(), String::new()));
        } else if trimmed.is_empty() {
            flush(&mut blocks, &mut para, &mut items);
        } else if let Some((level, text)) = heading(line) {
            flush(&mut blocks, &mut para, &mut items);
            blocks.push(Block::Heading { level, text: text.to_string() });
        } else if trimmed.len() >= 3 && (trimmed.chars().all(|c| c == '-') || trimmed.chars().all(|c| c == '*')) {
            flush(&mut blocks, &mut para, &mut items);
            blocks.push(Block::Rule);
        } else if let Some((indent, number, text)) = list_item(line) {
            if !para.is_empty() {
                blocks.push(Block::Paragraph(para.join(" ")));
                para.clear();
            }
            items.push(ListItem { level: (indent / 2).min(6) as u8, number, text: text.to_string() });
        } else if let Some(last) = items.last_mut() {
            // A continuation line of the previous list item.
            last.text.push(' ');
            last.text.push_str(trimmed);
        } else {
            para.push(trimmed);
        }
    }
    if let Some((lang, body)) = code {
        // Unterminated fence: keep what we have.
        blocks.push(Block::Code { lang, code: body.trim_end_matches('\n').to_string() });
    }
    flush(&mut blocks, &mut para, &mut items);
    blocks
}

/// Split inline text into styled spans (`code`, **bold**). Unmatched
/// markers are kept as literal text.
pub fn parse_inline(text: &str) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut cur = String::new();
    let mut bold = false;
    let mut i = 0;

    fn push(spans: &mut Vec<Span>, text: &str, bold: bool, code: bool) {
        if text.is_empty() {
            return;
        }
        if let Some(last) = spans.last_mut()
            && last.bold == bold
            && last.code == code
        {
            last.text.push_str(text);
            return;
        }
        spans.push(Span { text: text.to_string(), bold, code });
    }

    while i < text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            push(&mut spans, &cur, bold, false);
            cur.clear();
            push(&mut spans, &after[..end], bold, true);
            i += end + 2;
        } else if let Some(after) = rest.strip_prefix("**")
            && (bold || after.contains("**"))
        {
            push(&mut spans, &cur, bold, false);
            cur.clear();
            bold = !bold;
            i += 2;
        } else {
            let c = rest.chars().next().unwrap_or(' ');
            cur.push(c);
            i += c.len_utf8();
        }
    }
    push(&mut spans, &cur, bold, false);
    spans
}

/// Lay out inline markdown as one wrapped text job.
pub fn inline_job(ui: &Ui, text: &str, style: TextStyle) -> LayoutJob {
    let body = style.resolve(ui.style());
    let mono = egui::FontId::new(body.size * 0.95, egui::FontFamily::Monospace);
    let visuals = ui.visuals();
    let mut job = LayoutJob::default();
    for span in parse_inline(text) {
        let color = if span.bold { visuals.strong_text_color() } else { visuals.text_color() };
        let format = if span.code {
            TextFormat { font_id: mono.clone(), color, background: visuals.code_bg_color, ..Default::default() }
        } else {
            TextFormat { font_id: body.clone(), color, ..Default::default() }
        };
        job.append(&span.text, 0.0, format);
    }
    job
}

/// Plain text of inline markdown (markers removed), e.g. for headings.
pub fn plain_text(text: &str) -> String {
    parse_inline(text).into_iter().map(|s| s.text).collect()
}

/// Render markdown into the ui.
pub fn render(ui: &mut Ui, src: &str) {
    let body_size = TextStyle::Body.resolve(ui.style()).size;
    for block in parse_blocks(src) {
        match block {
            Block::Heading { level, text } => {
                let text = plain_text(&text);
                ui.add_space(if level == 1 { 4.0 } else { 8.0 });
                let rich = match level {
                    1 => RichText::new(text).heading(),
                    2 => RichText::new(text).strong().size(body_size * 1.3),
                    _ => RichText::new(text).strong().size(body_size * 1.1),
                };
                ui.label(rich);
                ui.add_space(2.0);
            }
            Block::Paragraph(text) => {
                ui.add(egui::Label::new(inline_job(ui, &text, TextStyle::Body)).wrap_mode(TextWrapMode::Wrap));
                ui.add_space(4.0);
            }
            Block::List(items) => {
                for item in items {
                    ui.horizontal_top(|ui| {
                        ui.add_space(8.0 + 16.0 * item.level as f32);
                        let marker = match item.number {
                            Some(n) => format!("{n}."),
                            None if item.level == 0 => "•".to_string(),
                            None => "–".to_string(),
                        };
                        ui.label(marker);
                        let job = inline_job(ui, &item.text, TextStyle::Body);
                        ui.add(egui::Label::new(job).wrap_mode(TextWrapMode::Wrap));
                    });
                }
                ui.add_space(4.0);
            }
            Block::Code { lang, code } => {
                let asm = matches!(lang.to_ascii_lowercase().as_str(), "" | "asm" | "mips" | "s" | "assembly");
                code_block(ui, &code, asm);
                ui.add_space(4.0);
            }
            Block::Rule => {
                ui.separator();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str, bold: bool, code: bool) -> Span {
        Span { text: text.into(), bold, code }
    }

    #[test]
    fn headings_paragraphs_and_lists() {
        let src = "# Title\n\nFirst line\nsecond line.\n\n## Steps\n- one\n- two `x`\n  continued\n  - nested\n1. first\n\nEnd";
        let blocks = parse_blocks(src);
        assert_eq!(
            blocks,
            vec![
                Block::Heading { level: 1, text: "Title".into() },
                Block::Paragraph("First line second line.".into()),
                Block::Heading { level: 2, text: "Steps".into() },
                Block::List(vec![
                    ListItem { level: 0, number: None, text: "one".into() },
                    ListItem { level: 0, number: None, text: "two `x` continued".into() },
                    ListItem { level: 1, number: None, text: "nested".into() },
                    ListItem { level: 0, number: Some(1), text: "first".into() },
                ]),
                Block::Paragraph("End".into()),
            ]
        );
    }

    #[test]
    fn fenced_code_blocks() {
        let src = "Before:\n```asm\nmain:  li $v0, 10\n\n       syscall   # bye\n```\nAfter";
        let blocks = parse_blocks(src);
        assert_eq!(
            blocks,
            vec![
                Block::Paragraph("Before:".into()),
                Block::Code { lang: "asm".into(), code: "main:  li $v0, 10\n\n       syscall   # bye".into() },
                Block::Paragraph("After".into()),
            ]
        );
        // Markdown inside code is not interpreted, and an unterminated fence keeps its text.
        let blocks = parse_blocks("```\n# not a heading\n- not a list");
        assert_eq!(blocks, vec![Block::Code { lang: String::new(), code: "# not a heading\n- not a list".into() }]);
    }

    #[test]
    fn rules_and_edge_cases() {
        assert_eq!(
            parse_blocks("a\n---\nb"),
            vec![Block::Paragraph("a".into()), Block::Rule, Block::Paragraph("b".into())]
        );
        assert_eq!(parse_blocks(""), Vec::<Block>::new());
        assert_eq!(parse_blocks("#hashtag"), vec![Block::Paragraph("#hashtag".into())]);
        assert_eq!(parse_blocks("**bold** start"), vec![Block::Paragraph("**bold** start".into())]);
        assert_eq!(
            parse_blocks("Para\n- item"),
            vec![
                Block::Paragraph("Para".into()),
                Block::List(vec![ListItem { level: 0, number: None, text: "item".into() }])
            ]
        );
        assert_eq!(parse_blocks("### Deep ###"), vec![Block::Heading { level: 3, text: "Deep".into() }]);
        assert_eq!(
            parse_blocks("line\r\n\r\nnext"),
            vec![Block::Paragraph("line".into()), Block::Paragraph("next".into())]
        );
    }

    #[test]
    fn inline_styles() {
        assert_eq!(parse_inline("plain"), vec![span("plain", false, false)]);
        assert_eq!(
            parse_inline("use `add` now"),
            vec![span("use ", false, false), span("add", false, true), span(" now", false, false)]
        );
        assert_eq!(
            parse_inline("a **b `c`** d"),
            vec![span("a ", false, false), span("b ", true, false), span("c", true, true), span(" d", false, false)]
        );
        // Unmatched markers stay literal.
        assert_eq!(parse_inline("2 ** 3 and `x"), vec![span("2 ** 3 and `x", false, false)]);
        assert_eq!(parse_inline("**"), vec![span("**", false, false)]);
        assert_eq!(parse_inline("é**ü**"), vec![span("é", false, false), span("ü", true, false)]);
        assert_eq!(plain_text("The **$sp** register `x`"), "The $sp register x");
    }

    #[test]
    fn renders_every_block_kind() {
        let src = "# Loops\n\nA **loop** repeats code; `bne` jumps back.\n\n## Steps\n\
                   - set a counter\n  - nested detail\n1. numbered\n\n---\n\n\
                   ```asm\nloop: addi $t0, $t0, -1\n      bnez $t0, loop   # again\n```\n\n\
                   ```text\nplain output\n```\n### Unterminated\n```\nlast";
        let mut h = super::super::test_support::Harness::new();
        for width in [800.0, 120.0] {
            h.screen = eframe::egui::vec2(width, 600.0);
            h.frames(2, |ui, _| {
                eframe::egui::ScrollArea::vertical().show(ui, |ui| render(ui, src));
            });
        }
    }
}
