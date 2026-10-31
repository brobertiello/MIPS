//! The start chooser of a blank document (WA §3.3.9, board WbWriteEmpty).
//!
//! While the document is blank (`text.trim().is_empty()`) and no program
//! runs, the code area is one editable row with the hint `# Type MIPS here,
//! or pick a starting point below`, and the rest of the pane shows, centred
//! and 600 px wide: `Start a program`, three cards (Blank program, Open
//! file…, From an example), up to five RECENT FILES with their day labels
//! (a missing file reads `not found — remove?`), and the drop hint.

use crate::clock;
use crate::examples::EXAMPLES;
use crate::settings::Settings;
use crate::theme::{Palette, ThemeId, palette};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, TypeRole, focus, metrics, table};
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, Color32, CursorIcon, FontId, Rect, Sense, TextFormat, UiBuilder, pos2, vec2};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The hint on the empty first row (Code font, `disabled`).
pub const HINT: &str = "# Type MIPS here, or pick a starting point below";
/// The chooser's title.
pub const TITLE: &str = "Start a program";
/// The eyebrow over the recent files.
pub const RECENT: &str = "RECENT FILES";
/// The line under the recent files.
pub const DROP_HINT: &str = "You can also drop a .asm or .s file anywhere in this window.";
/// The meta text of a recent file that no longer exists.
pub const NOT_FOUND: &str = "not found — remove?";
/// Recent files shown.
pub const RECENT_MAX: usize = 5;

/// Whether the chooser shows: a blank document while no program runs.
pub fn shows(text: &str, running: bool) -> bool {
    text.trim().is_empty() && !running
}

/// The three cards: title and description.
pub fn cards() -> [(&'static str, String); 3] {
    [
        ("Blank program", ".data / .text / main skeleton".to_string()),
        ("Open file…", ".asm or .s, Ctrl+O".to_string()),
        ("From an example", examples_line()),
    ]
}

/// `{N} examples, {first} → {last}` from the bundled examples' categories.
pub fn examples_line() -> String {
    let first = EXAMPLES.first().map_or("", |e| e.category).to_lowercase();
    let last = EXAMPLES.last().map_or("", |e| e.category).to_lowercase();
    format!("{} examples, {first} → {last}", EXAMPLES.len())
}

/// A folder as the chooser shows it: relative to the user's home when it
/// lies inside it (`Documents\CS-2200\labs\lab5`), else in full.
pub fn home_relative(folder: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| folder.strip_prefix(h).ok()) {
        Some(rel) if !rel.as_os_str().is_empty() => rel.display().to_string(),
        _ => folder.display().to_string(),
    }
}

/// The user's home folder (`USERPROFILE`, else `HOME`).
fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// One recent file, as checked when the chooser appeared.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentRow {
    pub path: PathBuf,
    pub name: String,
    pub folder: String,
    /// When the file was last modified (`None` when it is missing or unknown).
    pub modified: Option<SystemTime>,
    pub missing: bool,
}

/// The rows of the first [`RECENT_MAX`] recent files (reads each file's metadata).
pub fn recent_rows(paths: &[PathBuf], home: Option<&Path>) -> Vec<RecentRow> {
    paths
        .iter()
        .take(RECENT_MAX)
        .map(|path| {
            let meta = std::fs::metadata(path).ok().filter(|m| m.is_file());
            RecentRow {
                path: path.clone(),
                name: path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned()),
                folder: path.parent().map(|f| home_relative(f, home)).unwrap_or_default(),
                modified: meta.as_ref().and_then(|m| m.modified().ok()),
                missing: meta.is_none(),
            }
        })
        .collect()
}

/// The right-hand text of a row: `today 10:41` / `yesterday` / `Oct 12`, or `not found — remove?`.
pub fn meta_text(row: &RecentRow, now: SystemTime) -> String {
    if row.missing {
        return NOT_FOUND.to_string();
    }
    row.modified.map(|t| clock::day_label(t, now).unwrap_or_else(|| clock::ago(t, now))).unwrap_or_default()
}

/// What the user picked.
#[derive(Clone, Debug, PartialEq)]
pub enum StartAction {
    /// Blank program: insert the template.
    Blank,
    /// Open file…
    Open,
    /// From an example: show the Examples tab.
    Examples,
    /// A recent file.
    OpenRecent(PathBuf),
    /// `remove?` on a missing recent file.
    Remove(PathBuf),
}

/// The chooser's state from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct StartChooser {
    rows: Vec<RecentRow>,
    /// The recent files `rows` were checked for (once, when the chooser appears).
    checked: Option<Vec<PathBuf>>,
    /// Whether it was drawn last frame.
    visible: bool,
    /// Height of the block last frame, to centre it.
    block_h: f32,
}

impl StartChooser {
    /// Whether the chooser was drawn in the last frame.
    #[cfg(test)]
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// The document is not blank (any more): the next appearance checks the files again.
    pub fn hide(&mut self) {
        self.visible = false;
    }

    /// The recent-file rows as last checked.
    #[cfg(test)]
    pub fn rows(&self) -> &[RecentRow] {
        &self.rows
    }

    /// Draw the chooser centred in `rect`.
    pub fn show(&mut self, ui: &mut egui::Ui, rect: Rect, settings: &Settings, now: SystemTime) -> Option<StartAction> {
        let wanted: Vec<PathBuf> = settings.recent_files.iter().take(RECENT_MAX).cloned().collect();
        if !self.visible || self.checked.as_ref() != Some(&wanted) {
            self.rows = recent_rows(&wanted, home().as_deref());
            self.checked = Some(wanted);
        }
        self.visible = true;
        let s = metrics(ui).s;
        let width = wb::metrics::text_w(ui, 600.0, false).min(rect.width() - 48.0 * s).max(160.0);
        let height = if self.block_h > 0.0 { self.block_h } else { rect.height() / 2.0 };
        let top = (rect.center().y - height / 2.0).max(rect.top() + 12.0 * s);
        let block = Rect::from_min_size(pos2(rect.center().x - width / 2.0, top), vec2(width, rect.bottom() - top));
        let mut action = None;
        let inner = ui.scope_builder(UiBuilder::new().max_rect(block), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing = vec2(0.0, 14.0 * s);
            let p = palette(ui);
            ui.label(text::rich(ui, TypeRole::StartTitle, TITLE).color(p.ink));
            action = action.take().or(self.cards(ui, width, &p));
            if !self.rows.is_empty() {
                ui.add_space(6.0 * s);
                wb::eyebrow(ui, RECENT, wb::Tone::Muted);
                action = action.take().or(self.recent(ui, width, now, &p));
            }
            let hint =
                text::glyph_text(ui, TypeRole::Ui, DROP_HINT, Color32::PLACEHOLDER, TextWrapping::wrap_at_width(width));
            let (r, _) = ui.allocate_exact_size(vec2(width, hint.size().y), Sense::hover());
            hint.paint(ui.painter(), r.min, p.muted);
        });
        let used = inner.response.rect.height();
        if (used - self.block_h).abs() > 0.5 {
            self.block_h = used;
            ui.ctx().request_repaint();
        }
        action
    }

    /// The three cards in a row (gap 10): 2 px border, padding 12, title
    /// 14/700, description 12; the first on the primary fill.
    fn cards(&self, ui: &mut egui::Ui, width: f32, p: &Palette) -> Option<StartAction> {
        let s = metrics(ui).s;
        let gap = 10.0 * s;
        let pad = 12.0 * s;
        let card_w = (width - 2.0 * gap) / 3.0;
        // Phosphor sets every text role in Plex Mono.
        let mono = p.id == ThemeId::Phosphor;
        let title_font = FontId::new(14.0 * text::scale(ui.style(), false), text::family(ui.ctx(), mono, Weight::Bold));
        let cards = cards();
        let laid: Vec<(GlyphText, GlyphText)> = cards
            .iter()
            .map(|(title, desc)| {
                let wrap = TextWrapping::wrap_at_width(card_w - 2.0 * pad);
                // Placeholder colours: each card paints them in its own.
                let format = TextFormat::simple(title_font.clone(), Color32::PLACEHOLDER);
                let t = text::layout_glyphs(ui.ctx(), &[(title, format)], wrap.clone());
                let d = text::glyph_text(ui, TypeRole::Ui, desc, Color32::PLACEHOLDER, wrap);
                (t, d)
            })
            .collect();
        let inner_h = laid.iter().map(|(t, d)| t.size().y + 4.0 * s + d.size().y).fold(0.0, f32::max);
        let (row, _) = ui.allocate_exact_size(vec2(width, inner_h + 2.0 * pad), Sense::hover());
        let mut action = None;
        for (i, (title, desc)) in laid.iter().enumerate() {
            let rect = Rect::from_min_size(
                pos2(row.left() + i as f32 * (card_w + gap), row.top()),
                vec2(card_w, row.height()),
            );
            let response = ui.interact(rect, ui.id().with(("start_card", i)), Sense::click());
            let primary = i == 0;
            let (fill, fg, sub) = if primary {
                // Phosphor's primary fill is its inverted highlight: every glyph on it is primary_fg.
                let sub = if p.cur_ink.is_some() { p.primary_fg } else { p.on_primary_muted };
                (p.primary_bg, p.primary_fg, sub)
            } else if response.hovered() {
                (p.raised, p.ink, p.muted)
            } else {
                (p.panel, p.ink, p.muted)
            };
            let painter = ui.painter();
            painter.rect_filled(rect, 0.0, fill);
            let border =
                if primary { egui::Stroke::new(p.control_border.width, p.primary_bg) } else { p.control_border };
            painter.rect_stroke(rect.shrink(border.width / 2.0), 0.0, border, egui::StrokeKind::Middle);
            title.paint(painter, rect.min + vec2(pad, pad), fg);
            desc.paint(painter, rect.min + vec2(pad, pad + title.size().y + 4.0 * s), sub);
            focus::ring(ui, &response);
            if response.clicked() {
                action = Some([StartAction::Blank, StartAction::Open, StartAction::Examples][i].clone());
            }
            response.on_hover_cursor(CursorIcon::PointingHand);
        }
        action
    }

    /// The recent files: `[name folder | meta]` rows, padding 7/0, a dashed rule above each.
    fn recent(&self, ui: &mut egui::Ui, width: f32, now: SystemTime, p: &Palette) -> Option<StartAction> {
        let s = metrics(ui).s;
        let meta_w = wb::metrics::text_w(ui, 160.0, false);
        let left_w = (width - meta_w - 8.0 * s).max(40.0);
        let name_font = text::font_weighted(ui, TypeRole::Body13, Weight::SemiBold);
        let folder_font = text::font(ui, TypeRole::Ui);
        let row_h = text::row_height(ui, TypeRole::Body13) + 14.0 * s;
        let mut action = None;
        let saved = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing.y = 0.0;
        // The eyebrow keeps the block's 14 px gap; the rows follow it closely.
        for (i, row) in self.rows.iter().enumerate() {
            let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::click());
            let mut painter = ui.painter().clone();
            if row.missing {
                painter.multiply_opacity(0.7);
            }
            if response.hovered() && !row.missing {
                painter.rect_filled(rect, 0.0, p.raised);
            }
            if !row.missing {
                focus::ring(ui, &response);
            }
            table::dashed_rule(&painter, rect.top() + 0.5, rect.x_range(), p.dashed);
            let mut job = LayoutJob::single_section(row.name.clone(), TextFormat::simple(name_font.clone(), p.ink));
            job.append(&format!(" {}", row.folder), 0.0, TextFormat::simple(folder_font.clone(), p.muted));
            job.wrap = TextWrapping::truncate_at_width(left_w);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            painter.galley(pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, p.ink);
            let meta = meta_text(row, now);
            let color = if row.missing { p.error } else { p.muted };
            let laid = text::glyph_text(
                ui,
                TypeRole::Ui,
                &meta,
                Color32::PLACEHOLDER,
                TextWrapping::truncate_at_width(meta_w),
            );
            let meta_rect = Rect::from_min_size(
                pos2(rect.right() - laid.size().x, rect.center().y - laid.size().y / 2.0),
                laid.size(),
            );
            laid.paint(&painter, meta_rect.min, color);
            if row.missing {
                let remove = ui.interact(meta_rect.expand(2.0 * s), ui.id().with(("start_remove", i)), Sense::click());
                focus::ring(ui, &remove);
                if remove.clicked() {
                    action = Some(StartAction::Remove(row.path.clone()));
                }
                remove.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Remove it from the recent files");
            } else {
                if response.clicked() {
                    action = Some(StartAction::OpenRecent(row.path.clone()));
                }
                response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(row.path.display().to_string());
            }
        }
        ui.spacing_mut().item_spacing = saved;
        // The rows sat edge to edge; the drop hint keeps the block's gap below them.
        ui.add_space(saved.y);
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chooser_shows_for_blank_documents_only() {
        assert!(shows("", false));
        assert!(shows("  \n\t\n", false));
        assert!(!shows("nop", false));
        assert!(!shows("", true), "not while a program runs");
    }

    #[test]
    fn card_texts() {
        let [blank, open, example] = cards();
        assert_eq!(blank, ("Blank program", ".data / .text / main skeleton".to_string()));
        assert_eq!(open, ("Open file…", ".asm or .s, Ctrl+O".to_string()));
        assert_eq!(example.0, "From an example");
        assert_eq!(example.1, format!("{} examples, basics → advanced", EXAMPLES.len()));
    }

    #[test]
    fn folders_are_shown_relative_to_home() {
        let home = Path::new("C:/Users/ada");
        assert_eq!(
            home_relative(Path::new("C:/Users/ada/Documents/labs"), Some(home)),
            Path::new("Documents/labs").display().to_string()
        );
        assert_eq!(home_relative(Path::new("D:/USB/old_labs"), Some(home)), "D:/USB/old_labs");
        assert_eq!(home_relative(home, Some(home)), "C:/Users/ada");
        assert_eq!(home_relative(Path::new("/tmp/x"), None), "/tmp/x");
    }

    #[test]
    fn recent_rows_check_whether_files_exist() {
        let dir = std::env::temp_dir().join(format!("mips_start_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let present = dir.join("fact.asm");
        std::fs::write(&present, "nop\n").unwrap();
        let missing = dir.join("lab2.asm");
        let many: Vec<PathBuf> =
            std::iter::once(present.clone()).chain(std::iter::repeat_n(missing.clone(), 9)).collect();
        let rows = recent_rows(&many, Some(&dir));
        assert_eq!(rows.len(), RECENT_MAX);
        assert_eq!((rows[0].name.as_str(), rows[0].missing), ("fact.asm", false));
        assert!(rows[0].modified.is_some());
        assert!(rows[1].missing && rows[1].modified.is_none());
        let now = SystemTime::now();
        assert_eq!(meta_text(&rows[1], now), NOT_FOUND);
        assert!(meta_text(&rows[0], now).starts_with("today ") || meta_text(&rows[0], now) == "just now");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
