//! Program console (RB §9): everything the program prints (syscalls 1–4, 11,
//! 34–36, writes to stdout/stderr) plus an input bar for the read syscalls.
//!
//! * The tab bar carries ● LIVE while the program runs and the actions
//!   Load input…, ⟳ {file}, Copy, Save… and Clear ([`ConsolePanel::tab_bar_accessory`]);
//!   when the bar has no room they form a row at the top of the panel.
//! * Output can be huge (a runaway loop printing for minutes), so it is split
//!   into display rows once ([`lines::LineIndex`], updated incrementally and
//!   soft-wrapped at the panel width) and only the visible rows are drawn
//!   ([`output`]: control characters as tokens, five or more identical rows
//!   folded). The console keeps only its newest output; a strip above says
//!   how many lines it let go. Output sits at the bottom of the area, above
//!   a footer that says how the program ended.
//! * The input bar (36 px) shows what the program waits for and how a typed
//!   line will be taken ([`input::bar_state`]). Enter sends the line; a paste
//!   of several lines while a read waits puts the first line in the field and
//!   holds the rest, sent with it on Enter (Esc drops them); **Load input…**
//!   queues the lines of a text file.

pub mod input;
pub mod lines;
pub mod output;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use super::{Action, LogKind, PanelCtx, TabBadge};
use crate::files;
use crate::run_loop::group_thousands;
use crate::run_state::STUCK_REPEATS;
use crate::status_bar::NoteKind;
use crate::theme::{Palette, ThemeId, palette};
use crate::wb::button::small_button;
use crate::wb::focus;
use crate::wb::input::{FieldState, field_look};
use crate::wb::menu::menu_frame;
use crate::wb::metrics::{metrics, text_w};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, TypeRole, Weight};
use eframe::egui::text::{CCursor, CCursorRange, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Key, Layout, Margin, Popup, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use input::{BarFill, BarInputs, BarState, InputError, InputMode, NoteClick, NoteTone, ProgramState};
use lines::LineIndex;
use mips_core::io::Console;
use mips_core::isa::{Op, decode};
use mips_core::{Halt, Machine, Status};
use output::{Folds, Item, RowStyle};
use std::path::{Path, PathBuf};

/// Largest input file "Load input…" accepts.
const MAX_INPUT_FILE: u64 = 4 * 1024 * 1024;

/// Characters of queued input the note's popover shows.
const BUFFERED_SHOWN: usize = 200;

/// How much output the console keeps (DESIGN: `io::Console` retains 4 MiB).
const CONSOLE_KEEPS: &str = "4 MiB";

/// Identical rows at the end of the output from which a program stuck in an
/// exception loop gets the "Same output" footer (RB §9.2).
const STUCK_OUTPUT_ROWS: usize = 100;

/// The badge in the tab bar while the program runs.
pub const LIVE: &str = "● LIVE";
/// Placeholder with no program loaded.
pub const EMPTY_IDLE: &str = "Program output appears here when you run.";
/// Placeholder when the loaded program has not run yet.
pub const EMPTY_FRESH: &str = "Nothing printed yet — the program hasn\u{2019}t run since Reset.";
/// Placeholder when the program ran but printed nothing.
pub const EMPTY_RAN: &str = "The program hasn\u{2019}t printed anything yet.";
/// Placeholder when everything that was printed was dropped.
pub const EMPTY_DROPPED: &str = "(no newer output)";
/// The trimmed strip's link.
pub const SAVE_OUTPUT: &str = "Save output…";

/// Colour of the footer line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FooterTone {
    Ok,
    Warn,
    Error,
}

/// The console tab.
pub struct ConsolePanel {
    /// Display rows of `machine.console`.
    lines: LineIndex,
    /// Runs of identical rows in `lines`.
    folds: Folds,
    /// Text being typed in the input line.
    input: String,
    /// Why the last submission was rejected (the error state of the bar).
    error: Option<InputError>,
    /// Pasted lines held for later reads, sent after the field's line on Enter.
    queue: Vec<String>,
    /// Whether a console read was pending last frame (to focus the input once).
    was_waiting: bool,
    /// The file last queued with "Load input…" (offered again after a reset).
    input_file: Option<PathBuf>,
    /// The program's buffered input (its start, made visible, and the number
    /// of lines), with the buffer length and instruction count it was made
    /// for: a loaded file can hold megabytes, too much to copy every frame.
    buffered: Option<((usize, u64), String, usize)>,
    /// Where the tab body was drawn last (for the shots).
    #[cfg(test)]
    pub shown: Option<Rect>,
}

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsolePanel {
    /// An empty console view.
    pub fn new() -> Self {
        Self {
            lines: LineIndex::default(),
            folds: Folds::default(),
            input: String::new(),
            error: None,
            queue: Vec::new(),
            was_waiting: false,
            input_file: None,
            buffered: None,
            #[cfg(test)]
            shown: None,
        }
    }

    /// Widget id of the input line, e.g. for focusing it with
    /// `ctx.memory_mut(|m| m.request_focus(ConsolePanel::input_id()))`.
    pub fn input_id() -> egui::Id {
        egui::Id::new("console_input_line")
    }

    /// Draw the (fallback) action row, the trimmed strip, the output and the input bar.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        #[cfg(test)]
        {
            self.shown = Some(ui.max_rect());
        }
        let p = palette(ui);
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if cx.chrome.accessory_hidden {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0 * s), Sense::hover());
            let mut row = ui.new_child(
                UiBuilder::new()
                    .max_rect(rect.shrink2(vec2(8.0 * s, 0.0)))
                    .layout(Layout::right_to_left(Align::Center)),
            );
            self.tab_bar_accessory(&mut row, cx);
            dashed_rule(ui.painter(), rect.bottom() - 0.5, rect.x_range(), p.dashed);
        }
        if cx.machine.console.dropped_bytes() > 0 {
            self.trimmed_strip(ui, cx, &p);
        }
        let state = self.bar_state(cx);
        let fill = match state.fill {
            BarFill::Waiting => p.hi_bg,
            BarFill::Error => p.error_bg,
            BarFill::Panel => p.panel,
            BarFill::Disabled => p.raised,
        };
        egui::Panel::bottom("console_input_bar")
            .exact_size(36.0 * s)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(fill).inner_margin(Margin::symmetric((12.0 * s) as i8, 0)))
            .show(ui, |ui| self.input_bar(ui, cx, &p, &state));
        egui::CentralPanel::no_frame().show(ui, |ui| self.output(ui, cx, &p));
    }

    // ------------------------------------------------------------ tab bar

    /// The actions, right-aligned in a right-to-left `ui`, and ● LIVE at the
    /// left of the room they leave while the program runs (RB §2.3).
    fn actions(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        ui.spacing_mut().item_spacing.x = 6.0 * metrics(ui).s;
        // `Console::is_empty` is logical (nothing printed at all); the text
        // shown can be empty while old output was dropped.
        let shown = !cx.machine.console.text().is_empty();
        let empty = cx.machine.console.is_empty();
        if small_button(ui, "Clear", !empty)
            .on_hover_text("Erase the console output. The program is not affected.")
            .clicked()
        {
            cx.machine.console.clear();
        }
        let save = small_button(ui, "Save…", shown);
        let save = size_tip(
            save,
            &cx.machine.console,
            "Save the console output to a text file (for example to hand in a run).",
        );
        if save.clicked()
            && let Some(path) = save_dialog(cx)
        {
            self.save_output(cx, &path);
        }
        let copy = small_button(ui, "Copy", shown);
        let copy = size_tip(copy, &cx.machine.console, "Copy all console output to the clipboard.");
        if copy.clicked() {
            ui.ctx().copy_text(cx.machine.console.text().to_string());
            let size = size_label(&cx.machine.console);
            cx.note(NoteKind::Info, format!("Copied the console output ({size})"));
        }
        let accepting = cx.machine.status != Status::Idle && !cx.machine.is_halted();
        if let Some(path) = self.input_file.clone() {
            let name = files::display_name(&path);
            if small_button(ui, &format!("⟳ {name}"), accepting)
                .on_hover_text(format!(
                    "Queue {name} again, for example after a reset (F12) cleared the buffered input."
                ))
                .clicked()
            {
                self.load_input(cx, &path);
            }
        }
        let load = small_button(ui, "Load input…", accepting)
            .on_hover_text(
                "Queue the lines of a text file as console input: each line answers one read \
                 (read_int, read_string, ...), in order.",
            )
            .on_disabled_hover_text("Assemble a program (F3) first; its reads then take the file's lines.");
        if load.clicked()
            && let Some(path) = open_dialog(cx)
        {
            self.load_input(cx, &path);
        }
    }

    /// Write the console text to `path` and report the result.
    fn save_output(&mut self, cx: &mut PanelCtx, path: &Path) {
        let console = &cx.machine.console;
        let name = files::display_name(path);
        match write_output(path, console.text()) {
            Ok(()) => {
                let mut msg = format!("Console output saved to {name}.");
                let gone = console.dropped_bytes();
                if gone > 0 {
                    msg.push_str(&format!(
                        " The first {} bytes were no longer kept (the console keeps the newest {CONSOLE_KEEPS}).",
                        group_thousands(gone as u64)
                    ));
                }
                cx.log.push(LogKind::Success, format!("{msg} ({})", path.display()));
                cx.note(NoteKind::Success, msg);
            }
            Err(e) => {
                let msg = format!("Could not save {name}: {}", files::describe_io_error(&e));
                cx.log.push(LogKind::Error, msg.clone());
                cx.note(NoteKind::Error, msg);
            }
        }
    }

    /// Read `path` and queue its lines as input.
    fn load_input(&mut self, cx: &mut PanelCtx, path: &Path) {
        let name = files::display_name(path);
        if cx.machine.pending_request().is_some_and(|r| !r.is_console()) {
            cx.note(NoteKind::Error, "The program is waiting for an answer in its dialog window; answer it first.");
            return;
        }
        match read_input_file(path) {
            Ok(file) => {
                let mode = InputMode::from_request(cx.machine.pending_request());
                if file.text.is_empty() {
                    cx.note(NoteKind::Error, format!("{name} is empty: nothing was queued."));
                    return;
                }
                match block_submission(mode, &file.text) {
                    Ok(sub) => {
                        let lines = sub.lines;
                        cx.act(Action::SubmitInput(sub.text));
                        self.input_file = Some(path.to_path_buf());
                        let mut msg = format!(
                            "Queued {} line{} of input from {name}.",
                            group_thousands(lines as u64),
                            if lines == 1 { "" } else { "s" }
                        );
                        if file.lossy {
                            msg.push_str(" Some bytes were not valid UTF-8 and were replaced with '�'.");
                        }
                        if file.beyond_latin1 > 0 {
                            msg.push_str(&format!(
                                " {} character{} outside Latin-1 will be read as '?' (programs read bytes).",
                                file.beyond_latin1,
                                if file.beyond_latin1 == 1 { "" } else { "s" }
                            ));
                        }
                        cx.log.push(LogKind::Info, msg.clone());
                        cx.note(NoteKind::Info, msg);
                    }
                    Err(e) => {
                        self.error = Some(InputError { long: format!("The first line of {name}: {}", e.long), ..e });
                    }
                }
            }
            Err(msg) => {
                let msg = format!("Could not load {name}: {msg}");
                cx.log.push(LogKind::Error, msg.clone());
                cx.note(NoteKind::Error, msg);
            }
        }
    }

    // ------------------------------------------------------------ output

    /// `⋯ 48,210 earlier lines trimmed (keeping the newest 4 MiB) · Save output… saves the rest` (D39).
    fn trimmed_strip(&mut self, ui: &mut Ui, cx: &mut PanelCtx, p: &Palette) {
        let s = metrics(ui).s;
        let n = cx.machine.console.dropped_lines();
        let lead = format!(
            "⋯ {} earlier line{} trimmed (keeping the newest {CONSOLE_KEEPS}) · ",
            group_thousands(n),
            if n == 1 { "" } else { "s" }
        );
        let mut save = false;
        let frame = egui::Frame::NONE.fill(p.raised).inner_margin(Margin::symmetric((12.0 * s) as i8, (2.0 * s) as i8));
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                text::label_with_glyphs(ui, TypeRole::Caption, &lead, p.muted).on_hover_text(
                    "A program that prints without end would otherwise use up all memory. \
                     Stepping back still restores the output that is shown.",
                );
                save = caption_link(ui, SAVE_OUTPUT, p)
                    .on_hover_text("Save the output the console still keeps to a text file")
                    .clicked();
                text::label_with_glyphs(ui, TypeRole::Caption, " saves the rest", p.muted);
            });
        });
        if save && let Some(path) = save_dialog(cx) {
            self.save_output(cx, &path);
        }
    }

    /// The output rows (bottom-aligned, wrapped, folded) and the footer line.
    fn output(&mut self, ui: &mut Ui, cx: &mut PanelCtx, p: &Palette) {
        let s = metrics(ui).s;
        let style = RowStyle::new(ui, s);
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let inner = Rect::from_min_max(area.min + vec2(12.0, 6.0) * s, area.max - vec2(12.0, 6.0) * s);
        let bar_w = ui.spacing().scroll.allocated_width();
        self.lines.set_wrap_columns(Some(style.columns(inner.width() - bar_w)));
        let console = &cx.machine.console;
        let text = console.text();
        self.lines.update_at(text, console.dropped_bytes());
        self.folds.update(&self.lines, text);

        let footer = self.footer(cx);
        let footer_font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
        let footer_h = footer.as_ref().map_or(0.0, |_| 7.0 * s + ui.fonts_mut(|f| f.row_height(&footer_font)));
        let text_rect = Rect::from_min_max(inner.min, pos2(inner.max.x, (inner.max.y - footer_h).max(inner.min.y)));
        if let Some((line, tone)) = &footer {
            let color = match tone {
                FooterTone::Ok => p.ok,
                FooterTone::Warn => p.warn,
                FooterTone::Error => p.error,
            };
            let rule_y = text_rect.bottom() + 4.0 * s;
            dashed_rule(ui.painter(), rule_y + 0.5, inner.x_range(), p.border);
            let format = text::format_with(footer_font.clone(), TypeRole::Ui, Color32::PLACEHOLDER);
            let laid = text::layout_glyphs(
                ui.ctx(),
                &[(line.as_str(), format)],
                TextWrapping::truncate_at_width(inner.width()),
            );
            let at = pos2(inner.left(), rule_y + 3.0 * s);
            laid.paint(ui.painter(), at, color);
            let rect = Rect::from_min_size(at, laid.size());
            ui.interact(rect, ui.id().with("console_footer"), Sense::hover()).on_hover_text(line.as_str());
        }

        let machine = &*cx.machine;
        let text = machine.console.text();
        if text.is_empty() {
            let msg = match machine.status {
                Status::Idle => EMPTY_IDLE,
                _ if machine.console.dropped_bytes() > 0 => EMPTY_DROPPED,
                _ if machine.stats.instructions == 0 => EMPTY_FRESH,
                _ => EMPTY_RAN,
            };
            let format = text::format_with(style.font.clone(), TypeRole::Console, Color32::PLACEHOLDER);
            let laid =
                text::layout_glyphs(ui.ctx(), &[(msg, format)], TextWrapping::truncate_at_width(text_rect.width()));
            let row = Rect::from_min_max(pos2(text_rect.left(), text_rect.bottom() - style.row_h), text_rect.max);
            laid.paint(ui.painter(), pos2(row.left(), row.center().y - laid.size().y / 2.0), p.disabled);
            return;
        }

        let caret = executing(cx);
        let rows = self.lines.row_count();
        let last_empty = rows > 1 && self.lines.row(text, rows - 1).is_empty();
        let shown_rows = if last_empty && !caret { rows - 1 } else { rows };
        let map = self.folds.display(shown_rows);
        let n = map.count();
        let content_h = n as f32 * style.row_h;
        let mut body = ui.new_child(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)));
        body.spacing_mut().item_spacing = Vec2::ZERO;
        if content_h < text_rect.height() {
            body.add_space(text_rect.height() - content_h);
        }
        let lines = &self.lines;
        let mut expand = None;
        egui::ScrollArea::vertical()
            .id_salt("console_output")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(&mut body, style.row_h, n, |ui, range| {
                for d in range {
                    match map.item(d) {
                        Item::Row(i) => {
                            let size = vec2(ui.available_width(), style.row_h);
                            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                            if ui.is_rect_visible(rect) {
                                let painter = ui.painter();
                                let x = output::paint_row(ui, painter, rect, lines.row(text, i), &style, p, p.ink);
                                if caret && i == rows - 1 {
                                    output::paint_caret(painter, rect, x, &style, p.ink);
                                }
                            }
                        }
                        Item::Fold { start, more } => {
                            let size = vec2(ui.available_width(), style.row_h);
                            let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
                            let format = text::format_with(style.font.clone(), TypeRole::Console, Color32::PLACEHOLDER);
                            let fold = output::fold_text(more);
                            let laid = text::layout_glyphs(ui.ctx(), &[(&fold, format)], TextWrapping::no_max_width());
                            let color = if resp.hovered() { p.accent } else { p.muted };
                            laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), color);
                            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show every line");
                            if resp.clicked() {
                                expand = Some(start);
                            }
                        }
                    }
                }
            });
        if let Some(start) = expand {
            self.folds.expand(start);
        }
    }

    /// The footer line under the output (RB §9.2): how the program ended, a
    /// handler stuck printing the same line, or a silent division by zero.
    fn footer(&self, cx: &PanelCtx) -> Option<(String, FooterTone)> {
        if let Status::Halted(halt) = &cx.machine.status {
            let (icon, tone) = match halt {
                Halt::Exited { code: 0 } | Halt::DroppedOff { .. } => ("✔", FooterTone::Ok),
                Halt::Exited { .. } => ("⚠", FooterTone::Warn),
                Halt::Error(_) => ("✖", FooterTone::Error),
            };
            return Some((format!("{icon} {halt}"), tone));
        }
        let tail = self.folds.tail_run();
        if let Some(e) = cx.run_view.last_exception.filter(|e| e.handled && e.repeats >= STUCK_REPEATS)
            && tail >= STUCK_OUTPUT_ROWS
        {
            let what = decode(cx.machine.mem.peek_u32(e.pc)).map_or("instruction", |i| i.op.mnemonic());
            let line = format!(
                "⚠ Same output {}× — the handler keeps returning to the faulting {what}",
                group_thousands(tail as u64)
            );
            return Some((line, FooterTone::Warn));
        }
        div_footer(cx.machine).map(|line| (line, FooterTone::Warn))
    }

    // ------------------------------------------------------------ input bar

    /// Lines in the program's input buffer (cached, see `buffered`).
    fn buffered_lines(&mut self, machine: &Machine) -> usize {
        if machine.input.is_empty() {
            self.buffered = None;
            return 0;
        }
        let key = (machine.input.len(), machine.stats.instructions);
        if self.buffered.as_ref().is_none_or(|(k, _, _)| *k != key) {
            let pending = machine.input.pending();
            let shown = input::visible_input(&truncate_chars(&pending, BUFFERED_SHOWN));
            let lines = pending.matches('\n').count() + usize::from(!pending.ends_with('\n'));
            self.buffered = Some((key, shown, lines));
        }
        self.buffered.as_ref().map_or(0, |(_, _, n)| *n)
    }

    /// How the bar looks this frame.
    fn bar_state(&mut self, cx: &PanelCtx) -> BarState {
        let machine = &*cx.machine;
        let program = match &machine.status {
            Status::Idle => ProgramState::NotLoaded,
            Status::Halted(Halt::Error(_)) => ProgramState::Stopped,
            Status::Halted(_) => ProgramState::Finished,
            _ => ProgramState::Live,
        };
        if program != ProgramState::Live {
            self.input.clear();
            self.queue.clear();
            self.error = None;
        }
        let pending = machine.pending_request();
        let queued_lines = self.buffered_lines(machine);
        let running = cx.run.running;
        input::bar_state(&BarInputs {
            program,
            mode: InputMode::from_request(pending),
            dialog: pending.is_some_and(|r| !r.is_console()),
            typed: &self.input,
            error: self.error.as_ref(),
            queue: &self.queue,
            queued_lines,
            sleep_left: cx.run_view.sleep_left,
            goal: cx.run_view.goal.as_ref().filter(|_| running),
        })
    }

    /// Label, field and note (RB §9.1, §9.4), and what typing, pasting,
    /// Enter and Esc do.
    fn input_bar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, p: &Palette, st: &BarState) {
        let s = metrics(ui).s;
        let full = ui.max_rect().expand2(vec2(12.0 * s, 0.0));
        dashed_rule(ui.painter(), full.top() + 0.5, full.x_range(), p.dashed);
        let enabled = st.field != FieldState::Disabled;
        let pending = cx.machine.pending_request().cloned();
        let mode = InputMode::from_request(pending.as_ref());
        let waiting = enabled && mode.is_waiting();
        let input_id = Self::input_id();
        let before = (self.error.clone(), self.queue.len());
        let mut submit: Option<String> = None;

        // A paste of several lines (a single-line edit would turn the line
        // breaks into spaces).
        if enabled
            && ui.memory(|m| m.has_focus(input_id))
            && let Some(pasted) = take_multiline_paste(ui)
        {
            submit = self.paste(ui, mode, &pasted);
        }

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0 * s;
            // The label.
            let label_color = match st.fill {
                BarFill::Waiting => p.hi_ink,
                BarFill::Error => p.error,
                BarFill::Panel => p.muted,
                BarFill::Disabled => p.disabled,
            };
            let font = text::font_weighted(ui, TypeRole::CodeHint, Weight::SemiBold);
            let format = text::format_with(font, TypeRole::CodeHint, Color32::PLACEHOLDER);
            let laid = text::layout_glyphs(ui.ctx(), &[(st.label, format)], TextWrapping::no_max_width());
            let (rect, label) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), rect.min, label_color);
            match pending.as_ref().filter(|r| r.is_console()) {
                Some(r) => label.on_hover_text(format!(
                    "{}. The program is paused in a read syscall until you answer.",
                    r.prompt()
                )),
                None => label.on_hover_text("Text sent from here waits for the program's next read syscall."),
            };

            // The note is measured first: the field takes the rest.
            let note = (!st.note.is_empty()).then(|| {
                let max = text_w(ui, 330.0, false);
                text::glyph_text(
                    ui,
                    TypeRole::SmallButton,
                    &st.note,
                    Color32::PLACEHOLDER,
                    TextWrapping::truncate_at_width(max),
                )
            });
            let note_w = note.as_ref().map_or(0.0, |n| n.size().x + 8.0 * s);
            let field_w = (ui.available_width() - note_w).max(40.0 * s);
            let resp = self.field(ui, p, st, field_w);
            if resp.changed() {
                self.error = None;
            }
            if waiting && !self.was_waiting {
                resp.request_focus();
            }
            let lost = resp.lost_focus();
            let entered = lost && ui.input(|i| i.key_pressed(Key::Enter));
            let escaped = lost && ui.input(|i| i.key_pressed(Key::Escape));
            if escaped && !self.queue.is_empty() {
                // Esc drops the held lines and keeps the field (and its focus).
                self.queue.clear();
                resp.request_focus();
            }
            if submit.is_some() {
                resp.request_focus();
            } else if enabled && mode == InputMode::Char && !self.input.is_empty() {
                // read_char takes one key: send it as soon as it is typed.
                let c = self.input.remove(0);
                submit = Some(c.to_string());
            } else if enabled && entered {
                if mode == InputMode::Char {
                    submit = Some("\n".to_string());
                } else {
                    match input::validate(mode, &self.input) {
                        Ok(()) => {
                            let line = std::mem::take(&mut self.input);
                            let queued = std::mem::take(&mut self.queue);
                            submit =
                                Some(if queued.is_empty() { line } else { format!("{line}\n{}", queued.join("\n")) });
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                resp.request_focus();
            }

            if let Some(laid) = note {
                let color = match st.tone {
                    NoteTone::Waiting => p.hi_ink,
                    // Phosphor inverts highlights: text on hi_bg is hi_ink.
                    NoteTone::Warn if p.id == ThemeId::Phosphor && st.fill == BarFill::Waiting => p.hi_ink,
                    NoteTone::Warn => p.warn,
                    NoteTone::Error => p.error,
                    NoteTone::Muted => p.muted,
                    NoteTone::Faint => p.faint,
                };
                let clickable = st.click != NoteClick::None;
                let sense = if clickable { Sense::click() } else { Sense::hover() };
                let (rect, resp) = ui.allocate_exact_size(laid.size(), sense);
                laid.paint(ui.painter(), rect.min, color);
                if clickable && resp.hovered() {
                    let y = rect.bottom() - 1.0;
                    ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, color));
                }
                let tip = st.tip.clone().or_else(|| laid.galley.elided.then(|| st.note.clone()));
                let resp = match tip {
                    Some(tip) => resp.on_hover_text(tip),
                    None => resp,
                };
                if clickable {
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    Popup::menu(&resp).frame(menu_frame(p)).show(|ui| self.queue_popup(ui, cx, st.click));
                }
            }
        });
        self.was_waiting = waiting;
        if !waiting {
            self.error = None;
            self.queue.clear();
        }
        if let Some(text) = submit {
            self.error = None;
            cx.act(Action::SubmitInput(text));
        }
        if (self.error.clone(), self.queue.len()) != before {
            ui.ctx().request_repaint();
        }
    }

    /// The input field: a frameless `TextEdit` with the fixed
    /// [`ConsolePanel::input_id`] in a box painted for its state.
    fn field(&mut self, ui: &mut Ui, p: &Palette, st: &BarState, width: f32) -> Response {
        let s = metrics(ui).s;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0 * s), Sense::hover());
        let disabled = st.field == FieldState::Disabled;
        let (fill, _, color) = field_look(st.field, p);
        let radius = CornerRadius::same(p.btn_radius);
        ui.painter().rect_filled(rect, radius, fill);
        let font = text::font(ui, TypeRole::Input);
        let row = ui.fonts_mut(|f| f.row_height(&font));
        let inner = Rect::from_center_size(rect.center(), vec2((width - 16.0 * s).max(1.0), row));
        let hint = RichText::new(st.hint).font(font.clone()).color(if disabled { p.disabled } else { p.faint });
        let edit = egui::TextEdit::singleline(&mut self.input)
            .id(Self::input_id())
            .font(font)
            .text_color(color)
            .hint_text(hint)
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .desired_width(inner.width())
            .interactive(!disabled);
        let resp = ui.place(inner, edit).on_hover_text(if disabled {
            "Input is possible while a program is loaded and has not finished."
        } else {
            "Enter sends the line. Pasting several lines while a read waits puts the first one here and \
             sends the others after it, one per read; Load input… does the same with a file."
        });
        let shown = if st.field == FieldState::Normal && resp.has_focus() { FieldState::Focus } else { st.field };
        let (_, border, _) = field_look(shown, p);
        ui.painter().rect_stroke(rect, radius, border, StrokeKind::Inside);
        if resp.has_focus() {
            focus::ring_part(ui, &resp, rect);
        }
        resp
    }

    /// A paste of several lines. While a line read waits, the first line
    /// goes into the field (checked at once) and the others are held for
    /// later reads; otherwise (type-ahead, `read_char`) the block is sent at
    /// once. Returns the text to send now.
    fn paste(&mut self, ui: &Ui, mode: InputMode, pasted: &str) -> Option<String> {
        let input_id = Self::input_id();
        let cursor = egui::TextEdit::load_state(ui.ctx(), input_id)
            .and_then(|s| s.cursor.char_range())
            .map(|r| r.primary.index.0);
        let block = insert_at_char(&self.input, cursor, pasted);
        if mode.is_waiting() && mode != InputMode::Char {
            let normalised = block.replace("\r\n", "\n").replace('\r', "\n");
            let body = normalised.strip_suffix('\n').unwrap_or(&normalised);
            let mut lines = body.split('\n').map(str::to_string);
            let first = lines.next().unwrap_or_default();
            let rest: Vec<String> = lines.collect();
            self.error = input::validate(mode, &first)
                .err()
                .map(|e| InputError { long: format!("The first pasted line: {}", e.long), ..e });
            self.input = first;
            self.queue.splice(0..0, rest);
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), input_id) {
                let end = CCursor::new(self.input.chars().count());
                state.cursor.set_char_range(Some(CCursorRange::one(end)));
                state.store(ui.ctx(), input_id);
            }
            return None;
        }
        match block_submission(mode, &block) {
            Ok(sub) => {
                self.input.clear();
                Some(sub.text)
            }
            Err(e) => {
                self.error = Some(InputError { long: format!("The first pasted line: {}", e.long), ..e });
                None
            }
        }
    }

    /// The note's popover: the queued text and "Discard queued input".
    fn queue_popup(&mut self, ui: &mut Ui, cx: &mut PanelCtx, which: NoteClick) {
        let p = palette(ui);
        ui.set_max_width(text_w(ui, 360.0, false));
        let (title, shown) = match which {
            NoteClick::PasteQueue => {
                let n = self.queue.len();
                let joined = self.queue.join("\n");
                (
                    format!("{} pasted line{} held for later reads", n, if n == 1 { "" } else { "s" }),
                    input::visible_input(&truncate_chars(&joined, BUFFERED_SHOWN)),
                )
            }
            _ => {
                let lines = self.buffered.as_ref().map_or(0, |(_, _, n)| *n);
                let shown = self.buffered.as_ref().map(|(_, t, _)| t.clone()).unwrap_or_default();
                (
                    format!(
                        "Typed ahead, not read yet: {} line{}",
                        group_thousands(lines as u64),
                        if lines == 1 { "" } else { "s" }
                    ),
                    shown,
                )
            }
        };
        ui.label(text::rich(ui, TypeRole::Ui, title).color(p.ink));
        ui.add_space(4.0);
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            text::label_with_glyphs(ui, TypeRole::MonoSmall, &shown, p.body);
        });
        ui.add_space(6.0);
        if small_button(ui, "Discard queued input", true).clicked() {
            match which {
                NoteClick::PasteQueue => self.queue.clear(),
                _ => cx.machine.input.clear(),
            }
            ui.close();
        }
    }
}

/// The program is executing: the run loop is on and no read, dialog or
/// sleep (syscall 32) holds it (● LIVE and the block caret; board
/// WbRunSleeping shows neither).
fn executing(cx: &PanelCtx) -> bool {
    cx.run.running && cx.machine.pending_request().is_none() && cx.run_view.sleep_left.is_none()
}

/// `1,204 lines · 18,233 bytes of output`.
fn size_label(console: &Console) -> String {
    let text = console.text();
    let lines = console.dropped_lines()
        + text.matches('\n').count() as u64
        + u64::from(!text.is_empty() && !text.ends_with('\n'));
    format!(
        "{} line{} · {} bytes of output",
        group_thousands(lines),
        if lines == 1 { "" } else { "s" },
        group_thousands(console.len() as u64)
    )
}

/// `what`, then the output's size, as the tooltip of an action (computed only while hovered).
fn size_tip(resp: Response, console: &Console, what: &str) -> Response {
    resp.on_hover_ui(|ui| {
        ui.label(what);
        ui.label(size_label(console));
    })
}

/// A link in the Caption role (`accent`, underlined on hover).
fn caption_link(ui: &mut Ui, label: &str, p: &Palette) -> Response {
    let laid = text::glyph_text(ui, TypeRole::Caption, label, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let (rect, resp) = ui.allocate_exact_size(laid.size(), Sense::click());
    laid.paint(ui.painter(), rect.min, p.accent);
    if resp.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 2.0, Stroke::new(1.0, p.accent));
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// The badge after the tabs while the program runs.
fn live_badge(ui: &mut Ui) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font_weighted(ui, TypeRole::Micro, Weight::SemiBold);
    let format = text::format_with(font, TypeRole::Micro, Color32::PLACEHOLDER);
    let laid = text::layout_glyphs(ui.ctx(), &[(LIVE, format)], TextWrapping::no_max_width());
    let size = laid.size() + vec2(16.0, 2.0) * s;
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, p.ok);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.on_accent);
    }
    resp.on_hover_text("The program is running: its output appears as it is printed.")
}

/// The silent division by zero, once an `mflo` / `mfhi` read the unchanged
/// register: `⚠ line 25 divided by 0 — no exception, HI/LO unchanged, so mflo returned the old 6`.
fn div_footer(machine: &Machine) -> Option<String> {
    let div_pc = machine.last_div_by_zero()?;
    // The newest record of that division, then the first move from HI/LO after it.
    let newest = machine.trace.iter().rposition(|r| r.pc == div_pc);
    let start = newest.map_or(machine.trace.iter().len(), |i| i + 1);
    let read = machine.trace.iter().skip(start).find(|r| matches!(r.op, Some(Op::Mflo | Op::Mfhi)))?;
    let mv = decode(read.word)?;
    let old = if mv.op == Op::Mflo { machine.cpu.lo } else { machine.cpu.hi } as i32;
    let at = machine
        .program
        .as_deref()
        .and_then(|prog| prog.text_at(div_pc))
        .map_or_else(|| format!("0x{div_pc:08x}"), |e| format!("line {}", group_thousands(e.loc.line.into())));
    Some(format!("⚠ {at} divided by 0 — no exception, HI/LO unchanged, so {} returned the old {old}", mv.op.mnemonic()))
}

/// Remove a pasted text that contains a line break from this frame's input
/// events (so the single-line edit never sees it) and return it.
fn take_multiline_paste(ui: &Ui) -> Option<String> {
    ui.input_mut(|i| {
        let pos = i.events.iter().position(|e| matches!(e, egui::Event::Paste(s) if s.contains(['\n', '\r'])))?;
        match i.events.remove(pos) {
            egui::Event::Paste(s) => Some(s),
            _ => None,
        }
    })
}

/// `text` with `pasted` inserted at character index `cursor` (at the end when unknown).
fn insert_at_char(text: &str, cursor: Option<usize>, pasted: &str) -> String {
    let at = cursor.map_or(text.len(), |c| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b));
    format!("{}{pasted}{}", &text[..at], &text[at..])
}

/// At most `max` characters of `s`, with `…` when cut.
fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((b, _)) => format!("{}…", &s[..b]),
        None => s.to_string(),
    }
}

/// Several lines to hand to the program at once.
#[derive(Debug, PartialEq, Eq)]
struct BlockSubmission {
    /// The text for [`Action::SubmitInput`] (the shell adds the final newline
    /// for line reads; for `read_char` it is included here).
    text: String,
    /// Number of lines it holds.
    lines: usize,
}

/// Turn a block of text (a paste or a file) into one submission that puts
/// every line, each followed by a newline, into the input buffer. Line ends
/// are normalised (`\r\n` and lone `\r` become `\n`); a final line break does
/// not add an empty line. When the program is waiting for a number, the first
/// line must be one (the later lines are read by later syscalls, whatever they
/// are, so they are not checked).
fn block_submission(mode: InputMode, block: &str) -> Result<BlockSubmission, InputError> {
    let normalised = block.replace("\r\n", "\n").replace('\r', "\n");
    let body = normalised.strip_suffix('\n').unwrap_or(&normalised);
    let first = body.split('\n').next().unwrap_or("");
    input::validate(mode, first)?;
    let lines = body.split('\n').count();
    // `input_for_request` appends the newline of the last line, except for read_char.
    let text = if mode == InputMode::Char { format!("{body}\n") } else { body.to_string() };
    Ok(BlockSubmission { text, lines })
}

/// A decoded input file.
#[derive(Debug)]
struct InputFile {
    /// Text with `\n` line ends.
    text: String,
    /// Some bytes were not UTF-8.
    lossy: bool,
    /// Characters above U+00FF (programs read Latin-1 bytes, so they become `?`).
    beyond_latin1: usize,
}

/// Read an input file: UTF-8 (a byte-order mark is skipped; invalid bytes are
/// replaced), any line ends.
fn read_input_file(path: &Path) -> Result<InputFile, String> {
    let meta = std::fs::metadata(path).map_err(|e| files::describe_io_error(&e))?;
    if meta.len() > MAX_INPUT_FILE {
        return Err(format!(
            "the file is {} bytes; input files of up to {} bytes are accepted",
            group_thousands(meta.len()),
            group_thousands(MAX_INPUT_FILE)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| files::describe_io_error(&e))?;
    let decoded = files::decode_source(&bytes);
    let beyond_latin1 = decoded.text.chars().filter(|&c| u32::from(c) > 0xff).count();
    Ok(InputFile { text: decoded.text, lossy: decoded.lossy, beyond_latin1 })
}

/// Write console output to a file (UTF-8, `\n` line ends, as shown).
fn write_output(path: &Path, text: &str) -> std::io::Result<()> {
    files::write_atomic(path, text.as_bytes())
}

/// Default file name for saved output: `hello_output.txt` for `hello.asm`.
fn output_file_name(doc_name: &str) -> String {
    format!("{}_output.txt", files::stem(doc_name))
}

/// Ask where to save the console output.
fn save_dialog(cx: &PanelCtx) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Save console output")
        .add_filter("Text file (*.txt)", &["txt"])
        .add_filter("All files", &["*"])
        .set_file_name(output_file_name(&cx.doc.file_name()));
    if let Some(dir) = cx.doc.dir() {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file().map(|p| files::with_default_extension(p, "txt"))
}

/// Ask for an input file.
fn open_dialog(cx: &PanelCtx) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title("Load console input")
        .add_filter("Text files (*.txt, *.in)", &["txt", "in"])
        .add_filter("All files", &["*"]);
    if let Some(dir) = cx.doc.dir() {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_file()
}

/// Dock hooks (PLAN §3 C18).
impl ConsolePanel {
    /// The tab's badge (title suffix and mark): none for the console.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Load input…, ⟳ {file}, Copy, Save… and Clear, right-aligned, and
    /// ● LIVE after the tabs while the program runs (RB §2.3). `ui` lays out
    /// right to left.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        self.actions(ui, cx);
        if executing(cx) {
            let rest = ui.available_rect_before_wrap();
            if rest.width() > 0.0 {
                ui.scope_builder(UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)), |ui| {
                    live_badge(ui)
                });
            }
        }
    }
}

/// What the Compact console drawer shows when closed (RB §9.7).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConsoleSummary {
    pub last_line: String,
    pub input_note: String,
    pub waiting: bool,
}

/// Characters of the last console line a summary keeps (the drawer ellipsizes it anyway).
const SUMMARY_CHARS: usize = 200;

impl ConsolePanel {
    /// The closed drawer's summary (RB §9.7): the console's last line, e.g.
    /// `Enter n (0–12): 2`, and what the input line is waiting for, e.g.
    /// `nothing waiting` or `read_int waiting` (`waiting` opens the drawer).
    pub fn summary(&self, cx: &PanelCtx) -> ConsoleSummary {
        let machine = &*cx.machine;
        let pending = machine.pending_request();
        let mode = InputMode::from_request(pending);
        let waiting = machine.status != Status::Idle && !machine.is_halted() && mode.is_waiting();
        let input_note = match &machine.status {
            Status::Idle => "no program loaded".to_string(),
            Status::Halted(Halt::Error(_)) => "program stopped".to_string(),
            Status::Halted(_) => "program finished".to_string(),
            _ if waiting => format!("{} waiting", read_name(mode)),
            _ if pending.is_some() => "answer the dialog window first".to_string(),
            // Not counted: a loaded input file can queue megabytes, and this runs every frame.
            _ if !machine.input.is_empty() => "input queued for the next read".to_string(),
            _ => "nothing waiting".to_string(),
        };
        ConsoleSummary { last_line: last_line(machine.console.text()), input_note, waiting }
    }
}

/// The syscall a pending console read belongs to (RB §9.3 labels).
fn read_name(mode: InputMode) -> &'static str {
    match mode {
        InputMode::Int => "read_int",
        InputMode::Float => "read_float",
        InputMode::Double => "read_double",
        InputMode::Str { .. } => "read_string",
        InputMode::Char => "read_char",
        InputMode::File => "read (fd 0)",
        InputMode::TypeAhead => "input",
    }
}

/// The last line of console output with any text, ready to display; a very
/// long line keeps its end (the newest output), after a `…`.
fn last_line(text: &str) -> String {
    let line = text.trim_end_matches(['\n', '\r']).rsplit('\n').next().unwrap_or("").trim_end_matches('\r');
    // Only the end of the line is looked at: output can be one huge line.
    let cut = line.chars().rev().nth(SUMMARY_CHARS).is_some();
    let keep = if cut { SUMMARY_CHARS - 1 } else { SUMMARY_CHARS };
    let mut tail: Vec<char> = line.chars().rev().take(keep).collect();
    tail.reverse();
    let tail: String = tail.into_iter().collect();
    let shown = lines::display_row(&tail).into_owned();
    if cut { format!("…{shown}") } else { shown }
}
