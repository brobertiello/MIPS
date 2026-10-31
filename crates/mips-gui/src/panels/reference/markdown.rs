//! A lightweight markdown renderer for the tutorial topics.
//!
//! Supported (what `docs::Topic::body` promises, plus a few forgiving
//! extras): `#`/`##`/`###` headings, blank-line separated paragraphs, `- `
//! (and `* `, `+ `, `1. `) list items with indentation, fenced code blocks,
//! pipe tables (a header row, a `| --- |` separator and body rows, D53),
//! `inline code`, **bold** and `---` rules. Anything else is shown as plain
//! text.
//!
//! [`render`] draws a body as the Reference window's page does (WN §11):
//! paragraphs and lists in the BodyLarge role in `body`, `##` headings in H2,
//! code blocks on the `screen` token, tables with a bold header row and a
//! 1 px `cell_border` rule above each row, cells that hold only code in mono.

use super::widgets::{font_px, paint_laid, screen_code};
use crate::theme::palette;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Color32, FontId, Rect, Sense, TextStyle, Ui, pos2, vec2};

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
    /// A pipe table: the header cells and the body rows (inline markdown,
    /// trimmed). Rows shorter than the header are padded with empty cells.
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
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

/// The cells of a table row (`| a | b |` → `["a", "b"]`); a `|` inside an
/// inline code span does not split.
pub fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut cells = vec![String::new()];
    let mut in_code = false;
    for c in t.chars() {
        if c == '|' && !in_code {
            cells.push(String::new());
            continue;
        }
        if c == '`' {
            in_code = !in_code;
        }
        if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

/// Whether `line` is a table separator row (`| --- | :---: |`).
fn is_separator(line: &str) -> bool {
    let cells = table_cells(line);
    !cells.is_empty()
        && cells.iter().all(|c| {
            let d = c.strip_prefix(':').unwrap_or(c);
            let d = d.strip_suffix(':').unwrap_or(d);
            d.len() >= 3 && d.bytes().all(|b| b == b'-')
        })
}

/// Lines that start with `|` and end a table run: a table when the second
/// line is a separator, otherwise plain paragraph text.
fn table_or_text(lines: &[&str]) -> Block {
    if lines.len() >= 2 && is_separator(lines[1]) {
        let header = table_cells(lines[0]);
        let rows = lines[2..]
            .iter()
            .map(|l| {
                let mut cells = table_cells(l);
                cells.resize(header.len().max(cells.len()), String::new());
                cells
            })
            .collect();
        Block::Table { header, rows }
    } else {
        Block::Paragraph(lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" "))
    }
}

/// Split markdown source into blocks.
pub fn parse_blocks(src: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para: Vec<&str> = Vec::new();
    let mut items: Vec<ListItem> = Vec::new();
    let mut table: Vec<&str> = Vec::new();
    let mut code: Option<(String, String)> = None;

    fn flush<'a>(
        blocks: &mut Vec<Block>,
        para: &mut Vec<&'a str>,
        items: &mut Vec<ListItem>,
        table: &mut Vec<&'a str>,
    ) {
        if !para.is_empty() {
            blocks.push(Block::Paragraph(para.join(" ")));
            para.clear();
        }
        if !items.is_empty() {
            blocks.push(Block::List(std::mem::take(items)));
        }
        if !table.is_empty() {
            blocks.push(table_or_text(table));
            table.clear();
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
        if trimmed.starts_with('|') && para.is_empty() && items.is_empty() {
            table.push(trimmed);
            continue;
        }
        if !table.is_empty() {
            flush(&mut blocks, &mut para, &mut items, &mut table);
        }
        if let Some(fence) = trimmed.strip_prefix("```") {
            flush(&mut blocks, &mut para, &mut items, &mut table);
            code = Some((fence.trim().to_string(), String::new()));
        } else if trimmed.is_empty() {
            flush(&mut blocks, &mut para, &mut items, &mut table);
        } else if let Some((level, text)) = heading(line) {
            flush(&mut blocks, &mut para, &mut items, &mut table);
            blocks.push(Block::Heading { level, text: text.to_string() });
        } else if trimmed.len() >= 3 && (trimmed.chars().all(|c| c == '-') || trimmed.chars().all(|c| c == '*')) {
            flush(&mut blocks, &mut para, &mut items, &mut table);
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
    flush(&mut blocks, &mut para, &mut items, &mut table);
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

/// Lay out inline markdown as one wrapped text job (egui text styles; the
/// Bitmap panel's help uses it).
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

/// How inline markdown is set: the role of its plain runs, their colour, and
/// the colour of **bold** runs.
#[derive(Clone, Copy, Debug)]
pub struct InlineStyle {
    pub role: TypeRole,
    pub color: Color32,
    pub strong: Color32,
}

impl InlineStyle {
    /// Page text: BodyLarge in `body`, bold in `ink`.
    pub fn page(ui: &Ui) -> Self {
        let p = palette(ui);
        Self { role: TypeRole::BodyLarge, color: p.body, strong: p.ink }
    }
}

/// The text formats of inline markdown in `style`: plain, bold and code
/// (Plex Mono at the role's board size, with the role's line height).
fn inline_formats(ui: &Ui, style: InlineStyle) -> [TextFormat; 3] {
    let spec = text::spec(style.role);
    let plain = text::format(ui, style.role, style.color);
    let bold = text::format_with(text::font_weighted(ui, style.role, Weight::Bold), style.role, style.strong);
    let mono = font_px(ui, true, Weight::Regular, spec.mock_px);
    let code = TextFormat { font_id: mono, line_height: plain.line_height, ..plain.clone() };
    [plain, bold, code]
}

/// Inline markdown laid out in `style`, wrapped at `wrap` (painted glyphs
/// and fallbacks handled, so it reads in every family).
pub fn inline_text(ui: &Ui, text: &str, style: InlineStyle, wrap: TextWrapping) -> GlyphText {
    let [plain, bold, code] = inline_formats(ui, style);
    let spans = parse_inline(text);
    let runs: Vec<(&str, TextFormat)> = spans
        .iter()
        .map(|s| {
            let format = if s.code {
                TextFormat { color: if s.bold { style.strong } else { style.color }, ..code.clone() }
            } else if s.bold {
                bold.clone()
            } else {
                plain.clone()
            };
            (s.text.as_str(), format)
        })
        .collect();
    text::layout_glyphs(ui.ctx(), &runs, wrap)
}

/// A wrapped paragraph of inline markdown in `style`.
pub fn paragraph(ui: &mut Ui, text: &str, style: InlineStyle) {
    let laid = inline_text(ui, text, style, TextWrapping::wrap_at_width(ui.available_width().max(40.0)));
    paint_laid(ui, &laid);
}

/// Whether a table cell is code only: inline code spans separated by
/// commas, spaces or "and" (`$s0`-`$s7`, `$sp`), shown wholly in mono.
pub fn code_only(cell: &str) -> bool {
    let spans = parse_inline(cell);
    spans.iter().any(|s| s.code)
        && spans
            .iter()
            .filter(|s| !s.code)
            .all(|s| s.text.trim().chars().all(|c| matches!(c, ',' | ';' | '/' | '-' | '\u{2013}' | ' ')))
}

/// Gap between blocks (board px).
const BLOCK_GAP: f32 = 12.0;
/// Height of a table row (board px; 13 px text on a 28 px line).
const TABLE_ROW_H: f32 = 28.0;
/// Gap between table columns (board px).
const TABLE_GAP: f32 = 24.0;

/// Render markdown into the ui as a Reference page.
pub fn render(ui: &mut Ui, src: &str) {
    let s = metrics(ui).s;
    let p = palette(ui);
    let style = InlineStyle::page(ui);
    let saved = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    for (n, block) in parse_blocks(src).into_iter().enumerate() {
        if n > 0 {
            ui.add_space(BLOCK_GAP * s);
        }
        match block {
            Block::Heading { level, text } => {
                let role = match level {
                    1 => TypeRole::H1,
                    2 => TypeRole::H2,
                    _ => TypeRole::CardTitle,
                };
                let laid = text::glyph_text(ui, role, &plain_text(&text), p.ink, text::ui_wrapping(ui));
                paint_laid(ui, &laid);
            }
            Block::Paragraph(text) => paragraph(ui, &text, style),
            Block::List(items) => list(ui, &items, style),
            Block::Code { lang, code } => {
                let asm = matches!(lang.to_ascii_lowercase().as_str(), "" | "asm" | "mips" | "s" | "assembly");
                screen_code(ui, &code, asm);
            }
            Block::Rule => {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                ui.painter().hline(rect.x_range(), rect.center().y, egui::Stroke::new(1.0, p.cell_border));
            }
            Block::Table { header, rows } => table(ui, &header, &rows),
        }
    }
    ui.spacing_mut().item_spacing = saved;
}

/// Bulleted and numbered items, 6 px apart, nested by indentation.
fn list(ui: &mut Ui, items: &[ListItem], style: InlineStyle) {
    let s = metrics(ui).s;
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            ui.add_space(6.0 * s);
        }
        let marker = match item.number {
            Some(n) => format!("{n}."),
            None if item.level == 0 => "\u{2022}".to_string(),
            None => "\u{2013}".to_string(),
        };
        let indent = (4.0 + 18.0 * f32::from(item.level)) * s;
        let marker_w = 16.0 * s;
        let width = (ui.available_width() - indent - marker_w).max(40.0);
        let laid = inline_text(ui, &item.text, style, TextWrapping::wrap_at_width(width));
        let mark = text::layout_glyphs(
            ui.ctx(),
            &[(&marker, text::format(ui, style.role, style.color))],
            TextWrapping::no_max_width(),
        );
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), laid.size().y), Sense::hover());
        if ui.is_rect_visible(rect) {
            mark.paint(ui.painter(), pos2(rect.left() + indent, rect.top()), style.color);
            laid.paint(ui.painter(), pos2(rect.left() + indent + marker_w, rect.top()), style.color);
        }
    }
}

/// One laid-out table cell.
struct Cell {
    laid: GlyphText,
}

/// Lay out a cell of `width` (`None`: one line, for measuring).
fn table_cell(ui: &Ui, cell: &str, header: bool, width: Option<f32>) -> Cell {
    let p = palette(ui);
    let wrap = width.map_or_else(TextWrapping::no_max_width, TextWrapping::wrap_at_width);
    let laid = if !header && code_only(cell) {
        let font: FontId = font_px(ui, true, Weight::Regular, 13.0);
        let format = TextFormat { font_id: font, color: p.body, ..Default::default() };
        text::layout_glyphs(ui.ctx(), &[(&plain_text(cell), format)], wrap)
    } else {
        let role = TypeRole::Body13;
        let (color, strong) = if header { (p.ink, p.ink) } else { (p.body, p.ink) };
        let source = if header { format!("**{}**", plain_text(cell)) } else { cell.to_string() };
        let mut laid = inline_text(ui, &source, InlineStyle { role, color, strong }, wrap.clone());
        if laid.size().y < 1.0 {
            laid = text::layout_glyphs(ui.ctx(), &[(" ", text::format(ui, role, color))], wrap);
        }
        laid
    };
    Cell { laid }
}

/// Column widths for a table `width` wide: every column but the last as wide
/// as its widest cell plus the gap (at most 40 % of the table), the last one
/// takes the rest.
pub fn column_widths(natural: &[f32], width: f32, gap: f32) -> Vec<f32> {
    let n = natural.len();
    if n == 0 {
        return Vec::new();
    }
    let mut widths: Vec<f32> = natural.iter().map(|w| (w + gap).min(width * 0.4)).collect();
    let used: f32 = widths[..n - 1].iter().sum();
    widths[n - 1] = (width - used).max(natural[n - 1].min(width * 0.3)).max(40.0);
    widths
}

/// A pipe table: a bold header row and the body rows, each row under a 1 px
/// `cell_border` rule (WinReference), 28 px rows, cells top-aligned.
fn table(ui: &mut Ui, header: &[String], rows: &[Vec<String>]) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width().max(120.0);
    let columns = header.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if columns == 0 {
        return;
    }
    let cell_at = |row: &[String], c: usize| row.get(c).map_or("", String::as_str).to_string();
    let mut natural = vec![0.0f32; columns];
    for (r, row) in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)).enumerate() {
        for (c, w) in natural.iter_mut().enumerate() {
            *w = w.max(table_cell(ui, &cell_at(row, c), r == 0, None).laid.size().x);
        }
    }
    let widths = column_widths(&natural, width, TABLE_GAP * s);
    let row_h = TABLE_ROW_H * s;
    for (r, row) in std::iter::once(header).chain(rows.iter().map(Vec::as_slice)).enumerate() {
        let cells: Vec<Cell> = (0..columns)
            .map(|c| {
                let room = if c + 1 == columns { widths[c] } else { widths[c] - TABLE_GAP * s };
                table_cell(ui, &cell_at(row, c), r == 0, Some(room.max(20.0)))
            })
            .collect();
        let height = cells.iter().map(|c| c.laid.size().y).fold(row_h, f32::max);
        let (rect, _) = ui.allocate_exact_size(vec2(width, height + 1.0), Sense::hover());
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let painter = ui.painter();
        painter.hline(rect.x_range(), rect.top() + 0.5, egui::Stroke::new(1.0, p.cell_border));
        let mut x = rect.left();
        for (c, cell) in cells.iter().enumerate() {
            let size = cell.laid.size();
            // One-line cells are centred on the row; wrapped ones start at its top.
            let y = if size.y <= row_h { rect.top() + 1.0 + (row_h - size.y) / 2.0 } else { rect.top() + 1.0 };
            let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(x + widths[c], rect.bottom()));
            cell.laid.paint(&painter.with_clip_rect(clip.intersect(painter.clip_rect())), pos2(x, y), p.body);
            x += widths[c];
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
    fn pipe_tables() {
        let src =
            "Intro.\n\n| Registers | Kept? |\n| --- | :---: |\n| `$s0`-`$s7`, `$sp` | **yes** |\n| `a|b` |\n\nAfter.";
        assert_eq!(
            parse_blocks(src),
            vec![
                Block::Paragraph("Intro.".into()),
                Block::Table {
                    header: vec!["Registers".into(), "Kept?".into()],
                    rows: vec![
                        vec!["`$s0`-`$s7`, `$sp`".into(), "**yes**".into()],
                        vec!["`a|b`".into(), String::new()],
                    ],
                },
                Block::Paragraph("After.".into()),
            ]
        );
        // A table ends at the first line that is not a row.
        assert_eq!(
            parse_blocks("| a | b |\n| --- | --- |\n| 1 | 2 |\nnext"),
            vec![
                Block::Table { header: vec!["a".into(), "b".into()], rows: vec![vec!["1".into(), "2".into()]] },
                Block::Paragraph("next".into()),
            ]
        );
        // Without a separator row the lines are text.
        assert_eq!(parse_blocks("| a | b |\n| 1 | 2 |"), vec![Block::Paragraph("| a | b | | 1 | 2 |".into())]);
        assert!(code_only("`$s0`-`$s7`, `$sp`, `$fp`"));
        assert!(code_only("`$ra`"));
        assert!(!code_only("you (the caller): `jal`"));
        assert!(!code_only("yes"));
        assert_eq!(column_widths(&[100.0, 50.0, 300.0], 800.0, 24.0), vec![124.0, 74.0, 602.0]);
        // Wide columns are held to 40 % so the last one keeps room.
        let w = column_widths(&[700.0, 400.0], 800.0, 24.0);
        assert_eq!(w[0], 320.0);
        assert!(w[1] >= 240.0, "{w:?}");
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
                   ```text\nplain output\n```\n\n| A | B |\n| --- | --- |\n| `x` | a long cell that wraps |\n\n\
                   ### Unterminated\n```\nlast";
        let mut h = super::super::test_support::Harness::new();
        for width in [800.0, 120.0] {
            h.screen = eframe::egui::vec2(width, 600.0);
            h.frames(2, |ui, _| {
                eframe::egui::ScrollArea::vertical().show(ui, |ui| render(ui, src));
            });
        }
        assert!(h.painted().contains("a long cell"), "{}", h.painted());
    }
}
