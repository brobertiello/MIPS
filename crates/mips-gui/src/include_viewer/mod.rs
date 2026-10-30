//! The "Included file" window: a read-only view of a `.include`d source file
//! (the editor holds only the main file), with line numbers, syntax
//! highlighting, the current-PC line, breakpoints (click the gutter to toggle
//! one) and the assembler's errors and warnings for that file.
//!
//! It opens when a message, a Text Segment row or a label points into an
//! included file, and when execution stops in one. Opening it never touches
//! the loaded program, so the debugging session goes on.

pub mod body;

use crate::dialogs::WindowCtx;
use crate::files;
use crate::theme::{Palette, palette};
use eframe::egui::{self, Color32, FontId, Id, RichText, TextFormat, text::LayoutJob};
use mips_core::Status;
use mips_core::assembler::{directive_names, pseudo_mnemonics};
use mips_core::isa::{Op, registers};
use mips_core::program::{Diagnostic, SourceFile, SourceLoc};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a piece of a line is, for colouring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    String,
    Number,
    Register,
    Instruction,
    Pseudo,
    Directive,
    Label,
    MacroParam,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '_' | '.' | '$')
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$')
}

/// End (byte index) of a quoted literal starting at `start`.
fn quoted_end(line: &str, start: usize, quote: char) -> usize {
    let mut chars = line[start..].char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == quote {
            return start + i + c.len_utf8();
        }
    }
    line.len()
}

/// Split one line into coloured pieces covering it completely, in order: a
/// small version of the editor's highlighter (mnemonic, directive, register,
/// number, string, comment, label definition, macro parameter).
pub fn highlight_line(line: &str) -> Vec<(std::ops::Range<usize>, Kind)> {
    let mut out: Vec<(std::ops::Range<usize>, Kind)> = Vec::new();
    let push = |out: &mut Vec<(std::ops::Range<usize>, Kind)>, r: std::ops::Range<usize>, k: Kind| {
        if let Some(last) = out.last_mut()
            && last.1 == k
            && last.0.end == r.start
        {
            last.0.end = r.end;
            return;
        }
        out.push((r, k));
    };
    // Whether the statement's mnemonic has been seen (labels come before it).
    let mut mnemonic_seen = false;
    let mut i = 0;
    while i < line.len() {
        let c = line[i..].chars().next().unwrap_or(' ');
        let start = i;
        if c == '#' {
            push(&mut out, i..line.len(), Kind::Comment);
            break;
        }
        if c == '"' || c == '\'' {
            i = quoted_end(line, i, c);
            push(&mut out, start..i, Kind::String);
            continue;
        }
        let signed_number = (c == '-' || c == '+')
            && line[i + 1..].starts_with(|d: char| d.is_ascii_digit())
            && !out.last().is_some_and(|(_, k)| matches!(k, Kind::Number | Kind::Register));
        if c.is_ascii_digit() || signed_number {
            i += 1;
            while i < line.len() && line[i..].starts_with(|d: char| d.is_ascii_alphanumeric() || d == '.') {
                i += 1;
            }
            push(&mut out, start..i, Kind::Number);
            continue;
        }
        if c == '%' && line[i + 1..].starts_with(is_ident_start) {
            i += 1;
            while i < line.len() && line[i..].starts_with(is_ident) {
                i += 1;
            }
            push(&mut out, start..i, Kind::MacroParam);
            continue;
        }
        if is_ident_start(c) {
            while i < line.len() && line[i..].starts_with(is_ident) {
                i += 1;
            }
            let word = &line[start..i];
            let label_def = !mnemonic_seen && line[i..].trim_start().starts_with(':');
            let kind = if word.starts_with('$')
                && (registers::parse_gpr(word).is_some() || registers::parse_fpr(word).is_some())
            {
                Kind::Register
            } else if label_def {
                Kind::Label
            } else if !mnemonic_seen {
                mnemonic_seen = true;
                let lower = word.to_ascii_lowercase();
                if lower.starts_with('.') {
                    if directive_names().contains(&lower.as_str()) { Kind::Directive } else { Kind::Plain }
                } else if Op::from_mnemonic(word).is_some() {
                    Kind::Instruction
                } else if pseudo_mnemonics().contains(&lower.as_str()) {
                    Kind::Pseudo
                } else {
                    Kind::Plain
                }
            } else {
                Kind::Plain
            };
            push(&mut out, start..i, kind);
            if label_def {
                // The colon belongs to the label.
                let colon = i + line[i..].find(':').unwrap_or(0) + 1;
                push(&mut out, i..colon, Kind::Label);
                i = colon;
            }
            continue;
        }
        i += c.len_utf8();
        push(&mut out, start..i, Kind::Plain);
    }
    out
}

fn color(kind: Kind, p: &Palette, plain: Color32) -> Color32 {
    match kind {
        Kind::Plain => plain,
        Kind::Comment => p.syn_comment,
        Kind::String => p.syn_string,
        Kind::Number => p.syn_number,
        Kind::Register => p.syn_register,
        Kind::Instruction => p.syn_instruction,
        Kind::Pseudo => p.syn_pseudo,
        Kind::Directive => p.syn_directive,
        Kind::Label => p.syn_label,
        Kind::MacroParam => p.syn_macro,
    }
}

/// A file's text as read from disk.
struct Loaded {
    lines: Vec<String>,
    modified: Option<SystemTime>,
    error: Option<String>,
    /// `egui` time of the last check for changes on disk.
    checked_at: f64,
}

/// How often an open file is checked for changes on disk (seconds).
const RECHECK_SECS: f64 = 1.0;

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn load(path: &Path, now: f64) -> Loaded {
    match files::read_source(path) {
        Ok(src) => Loaded {
            lines: src.text.split('\n').map(str::to_string).collect(),
            modified: modified(path),
            error: None,
            checked_at: now,
        },
        Err(e) => Loaded {
            lines: Vec::new(),
            modified: None,
            error: Some(format!("Could not read {}: {}.", path.display(), files::describe_io_error(&e))),
            checked_at: now,
        },
    }
}

/// What the window needs to know about the program and the machine.
pub struct ViewerCtx<'a> {
    /// The source files of the last assembly (index = `SourceLoc::file`).
    pub files: &'a [SourceFile],
    /// Where the PC is in the source, if it is at an assembled instruction.
    pub pc_loc: Option<SourceLoc>,
    /// Source lines that have a breakpoint.
    pub breakpoint_lines: &'a HashSet<SourceLoc>,
    /// Errors and warnings of the last assembly.
    pub diagnostics: &'a [Diagnostic],
    /// Files changed on disk since the program was assembled.
    pub stale: &'a [PathBuf],
}

/// Something the user did in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerEvent {
    /// Clicked the gutter of a line.
    ToggleBreakpoint(SourceLoc),
    /// Assemble again (the file changed on disk).
    Assemble,
}

/// The "Included file" window.
pub struct IncludeViewer {
    pub open: bool,
    /// Index of the file shown (into [`ViewerCtx::files`]).
    pub file: u16,
    /// Line to scroll to (1-based) on the next draw.
    scroll_to: Option<u32>,
    /// Scroll to the PC whenever it moves (within this file, or into another included file).
    pub follow_pc: bool,
    last_pc: Option<SourceLoc>,
    loaded: HashMap<PathBuf, Loaded>,
}

impl Default for IncludeViewer {
    fn default() -> Self {
        Self { open: false, file: 1, scroll_to: None, follow_pc: true, last_pc: None, loaded: HashMap::new() }
    }
}

impl IncludeViewer {
    /// Show `loc` (in an included file, `loc.file > 0`).
    pub fn open_at(&mut self, loc: SourceLoc) {
        self.open = true;
        self.file = loc.file.max(1);
        self.scroll_to = Some(loc.line);
    }

    /// Forget the files read so far (a new program was assembled: read them again).
    pub fn reload(&mut self) {
        self.loaded.clear();
    }

    /// The text of the file shown, as lines (for tests).
    #[cfg(test)]
    pub fn lines(&self, path: &Path) -> Option<&[String]> {
        self.loaded.get(path).map(|l| l.lines.as_slice())
    }

    /// Draw the window while open (PLAN §3 C15); returns what the user did.
    /// The files are those of the last build (`doc.last_build`), so the
    /// window also shows them after a failed assembly.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Vec<ViewerEvent> {
        if !self.open {
            return Vec::new();
        }
        let machine = &*wcx.machine;
        let breakpoint_lines: HashSet<SourceLoc> = match &machine.program {
            Some(p) => machine.breakpoints.iter().filter_map(|&a| p.text_at(a)).map(|e| e.loc).collect(),
            None => HashSet::new(),
        };
        let stale = wcx.doc.changed_includes();
        let pc_loc = if machine.status == Status::Idle { None } else { machine.source_loc_at_pc() };
        let files = wcx.doc.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice());
        let cx = ViewerCtx {
            files,
            pc_loc,
            breakpoint_lines: &breakpoint_lines,
            diagnostics: &wcx.doc.diagnostics,
            stale: &stale,
        };
        self.draw(ctx, &cx)
    }

    /// Draw the window (when open) over `cx`; returns what the user did.
    pub fn draw(&mut self, ctx: &egui::Context, cx: &ViewerCtx) -> Vec<ViewerEvent> {
        let mut events = Vec::new();
        if !self.open {
            return events;
        }
        let included: Vec<(u16, &SourceFile)> =
            cx.files.iter().enumerate().skip(1).map(|(i, f)| (i as u16, f)).collect();
        if included.is_empty() {
            self.open = false;
            return events;
        }
        if !included.iter().any(|(i, _)| *i == self.file) {
            self.file = included[0].0;
        }
        // Follow the PC when it moves within included code (a line just asked
        // for with `open_at` is shown first).
        if self.follow_pc && cx.pc_loc != self.last_pc {
            if let Some(loc) = cx.pc_loc.filter(|l| l.file > 0 && (l.file as usize) < cx.files.len())
                && self.scroll_to.is_none()
            {
                self.file = loc.file;
                self.scroll_to = Some(loc.line);
            }
            self.last_pc = cx.pc_loc;
        }
        let file = &cx.files[self.file as usize];
        let now = ctx.input(|i| i.time);
        if let Some(path) = &file.path {
            let reload = match self.loaded.get(path) {
                None => true,
                Some(l) => now - l.checked_at >= RECHECK_SECS && modified(path) != l.modified,
            };
            if reload {
                self.loaded.insert(path.clone(), load(path, now));
            } else if let Some(l) = self.loaded.get_mut(path)
                && now - l.checked_at >= RECHECK_SECS
            {
                l.checked_at = now;
            }
        }
        let mut open = self.open;
        let title = format!("Included file: {}", file.name);
        egui::Window::new(title)
            .id(Id::new("mips-include-viewer"))
            .open(&mut open)
            .resizable(true)
            .default_width(560.0)
            .default_height(420.0)
            .show(ctx, |ui| {
                let p = palette(ui);
                ui.horizontal_wrapped(|ui| {
                    if included.len() > 1 {
                        egui::ComboBox::from_id_salt("mips-include-file").selected_text(file.name.clone()).show_ui(
                            ui,
                            |ui| {
                                for (i, f) in &included {
                                    ui.selectable_value(&mut self.file, *i, f.name.clone());
                                }
                            },
                        );
                    }
                    ui.checkbox(&mut self.follow_pc, "Follow PC").on_hover_text(
                        "Scroll to the instruction about to execute whenever it is in an included file.",
                    );
                    ui.label(RichText::new("read-only").weak()).on_hover_text(
                        "The editor holds the main file only. Edit this file in another editor (the simulator \
                         notices the change and reassembles on the next Run or Step), or open it with File › \
                         Open, which closes the program being debugged.",
                    );
                });
                if let Some(path) = &file.path {
                    ui.label(RichText::new(path.display().to_string()).weak().small());
                    if cx.stale.iter().any(|s| s == path) {
                        ui.label(
                            RichText::new(
                                "This file changed on disk since the program was assembled: press F3 (or Run / \
                                 Step) to assemble it again.",
                            )
                            .color(p.warning),
                        );
                    }
                }
                ui.separator();
                let Some(loaded) = file.path.as_ref().and_then(|path| self.loaded.get(path)) else {
                    ui.label(RichText::new("The file's location is unknown.").color(p.error));
                    return;
                };
                if let Some(e) = &loaded.error {
                    ui.label(RichText::new(e).color(p.error));
                    return;
                }
                let scroll_to = self.scroll_to.take();
                if let Some(ev) = self.lines_view(ui, cx, &loaded.lines, scroll_to, &p) {
                    events.push(ev);
                }
            });
        self.open = open;
        events
    }

    fn lines_view(
        &self,
        ui: &mut egui::Ui,
        cx: &ViewerCtx,
        lines: &[String],
        scroll_to: Option<u32>,
        p: &Palette,
    ) -> Option<ViewerEvent> {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace) + 2.0;
        let digits = lines.len().max(1).to_string().len();
        let file = self.file;
        let pc_line = cx.pc_loc.filter(|l| l.file == file).map(|l| l.line);
        let diags: HashMap<u32, &Diagnostic> =
            cx.diagnostics.iter().filter(|d| d.loc.file == file).map(|d| (d.loc.line, d)).collect();
        let mut area = egui::ScrollArea::both().auto_shrink([false, false]);
        if let Some(line) = scroll_to {
            let avail = ui.available_height();
            let target = ((line.saturating_sub(1)) as f32 * row_height - avail / 3.0).max(0.0);
            area = area.vertical_scroll_offset(target);
        }
        let mut event = None;
        let plain = ui.visuals().text_color();
        area.show_rows(ui, row_height, lines.len(), |ui, range| {
            for idx in range {
                let line_no = idx as u32 + 1;
                let loc = SourceLoc::new(file, line_no);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    // Gutter: breakpoint dot (click to toggle), line number, PC arrow.
                    let has_bp = cx.breakpoint_lines.contains(&loc);
                    let (dot, sense) = ui.allocate_exact_size(egui::vec2(row_height, row_height), egui::Sense::click());
                    if has_bp {
                        ui.painter().circle_filled(dot.center(), row_height * 0.3, p.breakpoint);
                    } else if sense.hovered() {
                        ui.painter().circle_stroke(dot.center(), row_height * 0.3, (1.0, p.breakpoint));
                    }
                    if sense.on_hover_text("Click to set or remove a breakpoint on this line.").clicked() {
                        event = Some(ViewerEvent::ToggleBreakpoint(loc));
                    }
                    let number = format!("{line_no:>digits$}");
                    let diag = diags.get(&line_no);
                    let num_color = match diag {
                        Some(d) if d.is_error() => p.error,
                        Some(_) => p.warning,
                        None => p.muted,
                    };
                    let num = ui.label(RichText::new(number).monospace().color(num_color));
                    if let Some(d) = diag {
                        num.on_hover_text(&d.message);
                    }
                    let is_pc = pc_line == Some(line_no);
                    ui.label(
                        RichText::new(if is_pc { crate::toolbar::icons::RUN } else { " " })
                            .monospace()
                            .color(p.pc_marker),
                    );
                    let mut job = LayoutJob::default();
                    let text = &lines[idx];
                    for (r, kind) in highlight_line(text) {
                        let mut format = TextFormat::simple(font.clone(), color(kind, p, plain));
                        if is_pc {
                            format.background = p.current_line_bg;
                        }
                        job.append(&text[r], 0.0, format);
                    }
                    if job.sections.is_empty() {
                        job.append("", 0.0, TextFormat::simple(FontId::monospace(font.size), plain));
                    }
                    ui.add(egui::Label::new(job).extend());
                });
            }
        });
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<(String, Kind)> {
        highlight_line(line)
            .into_iter()
            .filter(|(r, _)| !line[r.clone()].trim().is_empty())
            .map(|(r, k)| (line[r].trim().to_string(), k))
            .collect()
    }

    #[test]
    fn lines_are_coloured_like_the_editor() {
        let k = kinds("helper: li $v0, 4   # print");
        assert_eq!(k[0], ("helper:".to_string(), Kind::Label));
        assert_eq!(k[1], ("li".to_string(), Kind::Pseudo));
        assert_eq!(k[2], ("$v0".to_string(), Kind::Register));
        assert_eq!(k[4], ("4".to_string(), Kind::Number));
        assert_eq!(k.last().unwrap(), &("# print".to_string(), Kind::Comment));
        let k = kinds("  lw $t0, -4($sp)");
        assert_eq!(k[0].1, Kind::Instruction);
        assert!(k.contains(&("-4".to_string(), Kind::Number)));
        let k = kinds("msg: .asciiz \"a # b\"");
        assert_eq!(k[1], (".asciiz".to_string(), Kind::Directive));
        assert_eq!(k[2], ("\"a # b\"".to_string(), Kind::String), "a # in a string is not a comment");
        assert_eq!(kinds("move $a0, %x")[3], ("%x".to_string(), Kind::MacroParam));
        // Every byte is covered, in order.
        for line in ["", "  ", "a: b: nop", "li $t0, 'é'", "\"unterminated", "x-1", "\t.word 1,2"] {
            let mut pos = 0;
            for (r, _) in highlight_line(line) {
                assert_eq!(r.start, pos, "{line:?}");
                pos = r.end;
            }
            assert_eq!(pos, line.len(), "{line:?}");
        }
    }

    #[test]
    fn the_window_shows_an_included_file_and_follows_the_pc() {
        let dir = std::env::temp_dir().join(format!("mips-gui-viewer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = dir.join("lib.asm");
        std::fs::write(&lib, "# helpers\nhelper: jr $ra\n").unwrap();
        let files = vec![
            SourceFile { name: "main.asm".into(), path: Some(dir.join("main.asm")) },
            SourceFile { name: "lib.asm".into(), path: Some(lib.clone()) },
        ];
        let bps: HashSet<SourceLoc> = [SourceLoc::new(1, 2)].into();
        let mut viewer = IncludeViewer::default();
        let ctx = egui::Context::default();
        let frame = |viewer: &mut IncludeViewer, pc: Option<SourceLoc>| {
            let cx = ViewerCtx { files: &files, pc_loc: pc, breakpoint_lines: &bps, diagnostics: &[], stale: &[] };
            let mut events = Vec::new();
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| events = viewer.draw(&ctx, &cx));
            out.textures_delta.clear();
            events
        };
        assert!(frame(&mut viewer, None).is_empty(), "closed: nothing drawn");
        viewer.open_at(SourceLoc::new(1, 2));
        frame(&mut viewer, None);
        assert_eq!(viewer.lines(&lib).map(<[String]>::len), Some(3));
        assert!(viewer.open);
        // The PC moving into the file is followed.
        viewer.file = 1;
        frame(&mut viewer, Some(SourceLoc::new(1, 2)));
        assert_eq!(viewer.last_pc, Some(SourceLoc::new(1, 2)));
        // Without included files there is nothing to show.
        let only_main = &files[..1];
        let cx = ViewerCtx { files: only_main, pc_loc: None, breakpoint_lines: &bps, diagnostics: &[], stale: &[] };
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
            viewer.draw(&ctx, &cx);
        });
        out.textures_delta.clear();
        assert!(!viewer.open);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
