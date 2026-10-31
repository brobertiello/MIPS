//! The Settings pages' previews (WN §5): the argv table of Program arguments,
//! the pseudo-instruction count behind the Assembler page's hover preview,
//! the Editor page's code preview and the Display page's theme cards.

use crate::panels::editor::highlight::{self, CodeStyle, TokenKind};
use crate::settings::ThemeChoice;
use crate::theme::{DARK, LIGHT, PHOSPHOR, Palette, palette};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, button, focus, metrics, table};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use mips_core::{Machine, Op, Program};
use std::collections::{BTreeMap, HashSet};

// ---------------------------------------------------------------- argv table

/// One row of "How the program will see them": name, where, value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgvRow {
    pub name: String,
    pub place: String,
    pub value: String,
}

/// The rows of the argv table for `args` (WN §5.2): `argc · $a0 · {n}`, then
/// one `argv[i] · {address} · "{arg}"` per argument, the strings laid out by
/// `Machine::program_args_layout` (each after the previous one's NUL).
pub fn argv_rows(args: &[String]) -> Vec<ArgvRow> {
    let mut rows = vec![ArgvRow { name: "argc".into(), place: "$a0".into(), value: args.len().to_string() }];
    if let Some(layout) = Machine::program_args_layout(args) {
        let mut addr = layout.strings;
        for (i, arg) in args.iter().enumerate() {
            rows.push(ArgvRow {
                name: format!("argv[{i}]"),
                place: format!("{addr:08x}"),
                value: format!("\"{arg}\""),
            });
            addr = addr.wrapping_add(arg.chars().count() as u32 + 1);
        }
    }
    rows
}

/// Draw the argv table: columns 110 | 110 | rest (mono 12.5, 24 px rows), a
/// dashed `cell_border` rule above every row.
pub fn argv_table(ui: &mut Ui, rows: &[ArgvRow]) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let col = crate::wb::metrics::text_w(ui, 110.0, true);
    let row_h = (24.0 * s).max(text::row_height(ui, TypeRole::Mono) + 4.0);
    let width = ui.available_width();
    let label = text::font_weighted(ui, TypeRole::Mono, Weight::SemiBold);
    let plain = text::font(ui, TypeRole::Mono);
    for row in rows {
        let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
        table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.cell_border);
        let cells = [
            (row.name.as_str(), label.clone(), p.label, 0.0),
            (row.place.as_str(), plain.clone(), p.muted, col),
            (row.value.as_str(), plain.clone(), p.ink, 2.0 * col),
        ];
        for (t, font, color, x) in cells {
            let format = TextFormat { font_id: font, color, ..Default::default() };
            let room = TextWrapping::truncate_at_width((rect.width() - x).max(1.0));
            let laid = text::layout_glyphs(ui.ctx(), &[(t, format)], room);
            laid.paint(ui.painter(), pos2(rect.left() + x, rect.center().y - laid.size().y / 2.0), color);
        }
    }
}

// ---------------------------------------------------------------- pseudo use

/// How a program uses pseudo-instructions and extended forms: the source
/// lines that would become errors with them off, by mnemonic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PseudoUse {
    pub lines: usize,
    /// (lower-case mnemonic, lines), most used first, then by name.
    pub by_mnemonic: Vec<(String, usize)>,
}

/// Count the source statements of `program` (main file and includes) whose
/// mnemonic exists only as a pseudo-instruction, or that expanded to more
/// than one word (extended forms), grouped by mnemonic (WN §5.3).
pub fn pseudo_use(program: &Program) -> PseudoUse {
    let mut seen = HashSet::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in program.text.iter().filter(|e| e.expansion_index == 0) {
        let mnemonic = entry.source.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
        if mnemonic.is_empty() {
            continue;
        }
        let pseudo_only = highlight::is_pseudo(&mnemonic) && Op::from_mnemonic(&mnemonic).is_none();
        if (pseudo_only || entry.expansion_len > 1) && seen.insert(entry.loc) {
            *counts.entry(mnemonic).or_default() += 1;
        }
    }
    let mut by_mnemonic: Vec<(String, usize)> = counts.into_iter().collect();
    by_mnemonic.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    PseudoUse { lines: seen.len(), by_mnemonic }
}

/// The text of the pseudo-off preview for `file` (WN §5.3).
pub fn pseudo_preview_text(used: &PseudoUse, file: &str) -> String {
    if used.lines == 0 {
        return format!("No line of {file} uses a pseudo-instruction.");
    }
    let list: Vec<String> = used.by_mnemonic.iter().map(|(m, n)| format!("{m} ×{n}")).collect();
    let lines = if used.lines == 1 { "1 line".to_string() } else { format!("{} lines", used.lines) };
    format!(
        "{lines} of {file} would become errors: {}. Changing the setting re-assembles the program (and resets a run).",
        list.join(", ")
    )
}

// ---------------------------------------------------------------- editor preview

/// The preview's five lines (numbers 30–34; `\t` = one Tab), as on the board.
pub const PREVIEW_LINES: [(u32, &str); 5] = [
    (30, "fact:   addi $sp, $sp, -8     # push frame"),
    (31, "\t\tsw   $ra, 4($sp)"),
    (32, "\t\tsw   $a0, 0($sp)"),
    (33, "\t\tslti $t0, $a0, 2      # n < 2 ?"),
    (34, "\t\tbeq  $t0, $zero, recurse"),
];

/// The highlighted line of the preview.
pub const PREVIEW_HOT_LINE: u32 = 33;

/// The middle dot a Tab's spaces are shown with.
pub const TAB_DOT: char = '·';

/// The preview's caption: "{code} pt code · two Tabs = {2 × tab} spaces (·)".
pub fn preview_caption(code_size: f32, tab_width: usize) -> String {
    format!("{code_size:.0} pt code · two Tabs = {} spaces ({TAB_DOT})", 2 * tab_width)
}

/// Draw the editor preview box: 1 px `border` on `input_bg`, mono at the
/// current code size on 1.7× rows, line numbers (40 px, right-aligned,
/// `faint`) unless they are off, leading Tabs as `tab_width` dots in
/// `faint`, the editor's syntax colours, line 33 on `hi_bg`.
pub fn editor_preview(ui: &mut Ui, tab_width: usize, line_numbers: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let style = CodeStyle::editor(ui);
    let font = style.font.clone();
    let row_h = (font.size * 24.0 / 14.0).round();
    let pad_y = 6.0 * s;
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, PREVIEW_LINES.len() as f32 * row_h + 2.0 * pad_y + 2.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter().clone();
    painter.rect(
        rect,
        CornerRadius::same(p.btn_radius.min(4)),
        p.input_bg,
        Stroke::new(1.0, p.border),
        StrokeKind::Inside,
    );
    let names = highlight::collect_names(&PREVIEW_LINES.map(|l| l.1).join("\n"));
    let num_w = 40.0 * s;
    let code_x = rect.left() + 1.0 + if line_numbers { num_w + 14.0 * s } else { 12.0 * s };
    let hot_state = table::RowState::Hot;
    for (i, (number, line)) in PREVIEW_LINES.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left() + 1.0, rect.top() + 1.0 + pad_y + i as f32 * row_h),
            vec2(rect.width() - 2.0, row_h),
        );
        let hot = *number == PREVIEW_HOT_LINE;
        if hot {
            painter.rect_filled(row, 0.0, p.hi_bg);
        }
        // Phosphor's highlight is inverted: one ink, no syntax colours on it.
        let ink = if hot { table::row_ink(hot_state, &p) } else { None };
        let number_color = if hot { ink.unwrap_or(p.muted) } else { p.faint };
        if line_numbers {
            let laid = ui.painter().layout_no_wrap(number.to_string(), font.clone(), number_color);
            painter.galley(
                pos2(row.left() + num_w - laid.size().x, row.center().y - laid.size().y / 2.0),
                laid,
                number_color,
            );
        }
        let job = preview_job(line, tab_width, &names, &style, &p, ink, hot);
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(code_x, row.center().y - galley.size().y / 2.0), galley, p.ink);
    }
    response
}

/// One preview line as a layout job: each leading Tab as `tab_width` dots in
/// `faint` (`muted` on the highlighted row), the rest highlighted.
fn preview_job(
    line: &str,
    tab_width: usize,
    names: &highlight::DocNames,
    style: &CodeStyle,
    p: &Palette,
    ink: Option<Color32>,
    hot: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let tabs = line.chars().take_while(|&c| c == '\t').count();
    let rest = &line[tabs..];
    if tabs > 0 {
        let dots: String = std::iter::repeat_n(TAB_DOT, tabs * tab_width).collect();
        let color = ink.unwrap_or(if hot { p.muted } else { p.faint });
        job.append(&dots, 0.0, TextFormat::simple(style.font.clone(), color));
    }
    for token in highlight::classify_line(rest, Some(names)) {
        let mut format = style.format(token.kind, p, p.ink, hot);
        if let Some(ink) = ink {
            format.color = ink;
        } else if hot && token.kind == TokenKind::Comment {
            format.color = p.muted;
        }
        format.valign = egui::Align::Min;
        job.append(&rest[token.range.clone()], 0.0, format);
    }
    job
}

// ---------------------------------------------------------------- theme cards

/// The four theme cards in card order, with their names.
pub const CARDS: [(ThemeChoice, &str); 4] = [
    (ThemeChoice::Light, "Light"),
    (ThemeChoice::Dark, "Dark"),
    (ThemeChoice::System, "Follow system"),
    (ThemeChoice::Phosphor, "Phosphor"),
];

/// A card's note (WN §5.5): " · selected" appended on the chosen one.
pub fn card_note(choice: ThemeChoice, os: egui::os::OperatingSystem, selected: bool) -> String {
    let note = match choice {
        ThemeChoice::Light => "Blueprint".to_string(),
        ThemeChoice::Dark => "the app’s default".to_string(),
        ThemeChoice::System => {
            let system = match os {
                egui::os::OperatingSystem::Windows => "Windows",
                egui::os::OperatingSystem::Mac => "macOS",
                _ => "your system",
            };
            format!("as {system} is set")
        }
        ThemeChoice::Phosphor => "new theme".to_string(),
    };
    if selected { format!("{note} · selected") } else { note }
}

/// The swatch colours of a theme: its `canvas`, then `ink`, `accent` and
/// `label` for the three bars (straight from the token tables).
pub fn swatch_colors(p: &Palette) -> [Color32; 4] {
    [p.canvas, p.ink, p.accent, p.label]
}

/// The palette a card's swatch shows (`System` shows Light and Dark halves).
pub fn card_palettes(choice: ThemeChoice) -> (&'static Palette, Option<&'static Palette>) {
    match choice {
        ThemeChoice::Light => (&LIGHT, None),
        ThemeChoice::Dark => (&DARK, None),
        ThemeChoice::System => (&LIGHT, Some(&DARK)),
        ThemeChoice::Phosphor => (&PHOSPHOR, None),
    }
}

/// Paint a swatch: the canvas with three bars (70 / 45 / 58 % wide, 6 px
/// tall, 4 px apart) in a 1 px `border`, padding 6.
fn paint_swatch(ui: &Ui, rect: Rect, colors: [Color32; 4], s: f32) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, colors[0]);
    let inner = rect.shrink(6.0 * s);
    for (i, (frac, color)) in [(0.70, colors[1]), (0.45, colors[2]), (0.58, colors[3])].into_iter().enumerate() {
        let top = inner.top() + i as f32 * 10.0 * s;
        let bar = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width() * frac, 6.0 * s));
        painter.rect_filled(bar.intersect(rect), 0.0, color);
    }
}

/// One theme card: border 1 px `border` (selected: 2 px `accent`), padding 8,
/// the swatch (46 px), a 12 px radio with the bold name, and the note
/// (11.5 `muted`, cut with "…"). Clicking it (or Space) selects it.
pub fn theme_card(ui: &mut Ui, rect: Rect, choice: ThemeChoice, name: &str, note: &str, selected: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let id = ui.id().with(("mips-settings-theme", name));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, name));
    if ui.is_rect_visible(rect) {
        let border = if selected { Stroke::new(2.0, p.accent) } else { Stroke::new(1.0, p.border) };
        let fill = if response.hovered() && !selected { p.raised } else { p.panel };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius.min(6)), fill, border, StrokeKind::Inside);
        let inner = rect.shrink(8.0 * s);
        let swatch = Rect::from_min_size(inner.min, vec2(inner.width(), 46.0 * s));
        let (left, right) = card_palettes(choice);
        match right {
            None => paint_swatch(ui, swatch, swatch_colors(left), s),
            Some(right) => {
                let half = swatch.width() / 2.0;
                let l = Rect::from_min_size(swatch.min, vec2(half, swatch.height()));
                let r = Rect::from_min_max(pos2(swatch.left() + half, swatch.top()), swatch.max);
                paint_swatch(ui, l, swatch_colors(left), s);
                paint_swatch(ui, r, swatch_colors(right), s);
            }
        }
        ui.painter().rect_stroke(swatch, 0.0, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let font = text::font_weighted(ui, TypeRole::Body13, Weight::Bold);
        let name_format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
        let radio = 12.0 * s;
        let room = TextWrapping::truncate_at_width((inner.width() - radio - 6.0 * s).max(1.0));
        let name_laid = text::layout_glyphs(ui.ctx(), &[(name, name_format)], room);
        let line_y = swatch.bottom() + 6.0 * s + name_laid.size().y.max(radio) / 2.0;
        button::paint_radio(ui, pos2(inner.left() + radio / 2.0, line_y), radio / 2.0, selected, true, &p);
        name_laid.paint(ui.painter(), pos2(inner.left() + radio + 6.0 * s, line_y - name_laid.size().y / 2.0), p.ink);
        let note_room = TextWrapping::truncate_at_width(inner.width().max(1.0));
        let note_laid = text::glyph_text(ui, TypeRole::Caption, note, Color32::PLACEHOLDER, note_room);
        let note_y = line_y + name_laid.size().y.max(radio) / 2.0 + 6.0 * s;
        note_laid.paint(ui.painter(), pos2(inner.left(), note_y), p.muted);
        focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Height of a theme card at the ui's sizes.
pub fn theme_card_h(ui: &Ui) -> f32 {
    let s = metrics(ui).s;
    let name_h = text::row_height(ui, TypeRole::Body13).max(12.0 * s);
    let note_h = text::row_height(ui, TypeRole::Caption);
    8.0 * s + 46.0 * s + 6.0 * s + name_h + 6.0 * s + note_h + 8.0 * s
}
