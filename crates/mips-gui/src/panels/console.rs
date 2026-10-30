//! Program console: everything the program prints (syscalls 1–4, 11, 34–36,
//! writes to stdout/stderr) plus an input line for the read syscalls.
//!
//! Output can be huge (a runaway loop printing for minutes), so it is split
//! into display rows once ([`lines::LineIndex`], updated incrementally: an
//! append, a step back or dropped old output costs about one row of work) and
//! only the visible rows are drawn. The console keeps only its newest output
//! (`Console::dropped_bytes` counts what it let go); the view says how much
//! is not shown.
//!
//! Input: Enter sends the line; pasting several lines (or **Load input…**
//! with a text file) queues every line, in order, one per read.

pub mod input;
pub mod lines;
pub mod output;

use super::reference::widgets::{copy_button, empty_state};
use super::{Action, LogKind, PanelCtx};
use crate::files;
use crate::panels::TabBadge;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use eframe::egui::{self, Key, RichText, TextStyle, TextWrapMode, Ui};
use input::InputMode;
use lines::LineIndex;
use mips_core::io::Console;
use mips_core::{Halt, Status};
use std::path::{Path, PathBuf};

/// Largest input file "Load input…" accepts.
const MAX_INPUT_FILE: u64 = 4 * 1024 * 1024;

/// Characters of buffered input shown under the output.
const BUFFERED_SHOWN: usize = 200;

/// How long a toolbar notice (saved, loaded, ...) stays visible, in seconds.
const NOTICE_SECS: f64 = 8.0;

/// How much output the console keeps (DESIGN: `io::Console` retains 4 MiB).
const CONSOLE_KEEPS: &str = "4 MiB";

/// Logical offset of the first byte `console.text()` holds: the bytes of
/// older output the console no longer keeps.
fn dropped(console: &Console) -> usize {
    console.dropped_bytes()
}

/// A short message in the toolbar.
#[derive(Clone, Debug)]
struct Notice {
    text: String,
    error: bool,
    until: f64,
}

/// The console tab.
pub struct ConsolePanel {
    /// Display rows of `machine.console`.
    lines: LineIndex,
    /// Text being typed in the input line.
    input: String,
    /// Why the last submission was rejected (shown under the input line).
    error: Option<String>,
    /// Whether a console read was pending last frame (to focus the input once).
    was_waiting: bool,
    /// The file last queued with "Load input…" (offered again after a reset).
    input_file: Option<PathBuf>,
    notice: Option<Notice>,
    /// The buffered-input line (its start, made visible, and the number of
    /// lines), with the buffer length and instruction count it was made for:
    /// a loaded file can hold megabytes, too much to copy every frame.
    buffered: Option<((usize, u64), String, usize)>,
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
            input: String::new(),
            error: None,
            was_waiting: false,
            input_file: None,
            notice: None,
            buffered: None,
        }
    }

    /// Widget id of the input line, e.g. for focusing it with
    /// `ctx.memory_mut(|m| m.request_focus(ConsolePanel::input_id()))`.
    pub fn input_id() -> egui::Id {
        egui::Id::new("console_input_line")
    }

    /// Draw the toolbar, the output and the input bar.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let pal = palette(ui);
        let console = &cx.machine.console;
        self.lines.update_at(console.text(), dropped(console));

        self.toolbar(ui, cx, &pal);

        egui::Panel::bottom("console_input_bar")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| self.input_bar(ui, cx, &pal));

        egui::CentralPanel::no_frame().show(ui, |ui| self.output(ui, cx, &pal));
    }

    fn set_notice(&mut self, ui: &Ui, text: impl Into<String>, error: bool) {
        let until = ui.input(|i| i.time) + NOTICE_SECS;
        self.notice = Some(Notice { text: text.into(), error, until });
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.horizontal_wrapped(|ui| {
            // `Console::is_empty` is logical (nothing printed at all); the text
            // shown can be empty while old output was dropped.
            let shown = !cx.machine.console.text().is_empty();
            let empty = cx.machine.console.is_empty();
            ui.add_enabled_ui(shown, |ui| {
                copy_button(ui, cx.machine.console.text(), "Copy all console output to the clipboard");
                if ui
                    .small_button("Save…")
                    .on_hover_text("Save the console output to a text file (for example to hand in a run).")
                    .clicked()
                    && let Some(path) = save_dialog(cx)
                {
                    self.save_output(ui, cx, &path);
                }
            });
            ui.add_enabled_ui(!empty, |ui| {
                if ui
                    .small_button("Clear")
                    .on_hover_text("Erase the console output. The program is not affected.")
                    .clicked()
                {
                    cx.machine.console.clear();
                }
            });
            ui.separator();
            let accepting = cx.machine.status != Status::Idle && !cx.machine.is_halted();
            ui.add_enabled_ui(accepting, |ui| {
                let load = ui
                    .small_button("Load input…")
                    .on_hover_text(
                        "Queue the lines of a text file as console input: each line answers one read \
                         (read_int, read_string, ...), in order.",
                    )
                    .on_disabled_hover_text("Assemble a program (F3) first; its reads then take the file's lines.");
                if load.clicked()
                    && let Some(path) = open_dialog(cx)
                {
                    self.load_input(ui, cx, &path);
                }
                if let Some(path) = self.input_file.clone() {
                    let name = files::display_name(&path);
                    if ui
                        .small_button(format!("⟳ {name}"))
                        .on_hover_text(format!(
                            "Queue {name} again, for example after a reset (F12) cleared the buffered input."
                        ))
                        .clicked()
                    {
                        self.load_input(ui, cx, &path);
                    }
                }
            });
            ui.separator();
            let rows = if shown { self.lines.row_count() } else { 0 };
            let bytes = cx.machine.console.len() as u64;
            ui.label(
                RichText::new(format!("{} lines · {} bytes", group_thousands(rows as u64), group_thousands(bytes)))
                    .small()
                    .color(pal.muted),
            )
            .on_hover_text("Size of the program's output so far");
            let now = ui.input(|i| i.time);
            if let Some(n) = &self.notice {
                if now < n.until {
                    ui.label(RichText::new(&n.text).small().color(if n.error { pal.error } else { pal.success }));
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((n.until - now).max(0.05)));
                } else {
                    self.notice = None;
                }
            }
        });
        ui.separator();
    }

    /// Write the console text to `path` and report the result.
    fn save_output(&mut self, ui: &Ui, cx: &mut PanelCtx, path: &Path) {
        let console = &cx.machine.console;
        let name = files::display_name(path);
        match write_output(path, console.text()) {
            Ok(()) => {
                let mut msg = format!("Console output saved to {name}.");
                let gone = dropped(console);
                if gone > 0 {
                    msg.push_str(&format!(
                        " The first {} bytes were no longer kept (the console keeps the newest {CONSOLE_KEEPS}).",
                        group_thousands(gone as u64)
                    ));
                }
                cx.log.push(LogKind::Success, format!("{msg} ({})", path.display()));
                self.set_notice(ui, msg, false);
            }
            Err(e) => {
                let msg = format!("Could not save {name}: {}", files::describe_io_error(&e));
                cx.log.push(LogKind::Error, msg.clone());
                self.set_notice(ui, msg, true);
            }
        }
    }

    /// Read `path` and queue its lines as input.
    fn load_input(&mut self, ui: &Ui, cx: &mut PanelCtx, path: &Path) {
        let name = files::display_name(path);
        if cx.machine.pending_request().is_some_and(|r| !r.is_console()) {
            self.set_notice(ui, "The program is waiting for an answer in its dialog window; answer it first.", true);
            return;
        }
        match read_input_file(path) {
            Ok(file) => {
                let mode = InputMode::from_request(cx.machine.pending_request());
                if file.text.is_empty() {
                    self.set_notice(ui, format!("{name} is empty: nothing was queued."), true);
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
                        self.set_notice(ui, msg, false);
                    }
                    Err(e) => {
                        self.error = Some(format!("The first line of {name}: {e}"));
                    }
                }
            }
            Err(msg) => {
                let msg = format!("Could not load {name}: {msg}");
                cx.log.push(LogKind::Error, msg.clone());
                self.set_notice(ui, msg, true);
            }
        }
    }

    /// The scrolling output area.
    fn output(&mut self, ui: &mut Ui, cx: &PanelCtx, pal: &Palette) {
        let console = &cx.machine.console;
        let gone = dropped(console);
        if gone > 0 {
            ui.label(
                RichText::new(format!(
                    "⋯ {} earlier bytes not shown (the console keeps the newest {CONSOLE_KEEPS} of output)",
                    group_thousands(gone as u64)
                ))
                .small()
                .color(pal.muted),
            )
            .on_hover_text(
                "A program that prints without end would otherwise use up all memory. \
                 Stepping back still restores the output that is shown.",
            );
        }
        let text = console.text();
        if text.is_empty() {
            let msg = match cx.machine.status {
                Status::Idle => "Program output appears here. Assemble (F3) and run (F5) a program.",
                _ if gone > 0 => "(no newer output)",
                _ => "Program output appears here (nothing printed yet).",
            };
            empty_state(ui, msg);
            return;
        }
        let row_height = ui.text_style_height(&TextStyle::Monospace);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both().id_salt("console_output").auto_shrink([false, false]).stick_to_bottom(true).show_rows(
            ui,
            row_height,
            self.lines.row_count(),
            |ui, range| {
                for i in range {
                    let row = lines::display_row(self.lines.row(text, i));
                    if row.is_empty() {
                        ui.allocate_exact_size(egui::vec2(1.0, row_height), egui::Sense::hover());
                    } else {
                        ui.add(egui::Label::new(RichText::new(row).monospace()).wrap_mode(TextWrapMode::Extend));
                    }
                }
            },
        );
    }

    /// Input line, buffered-input line, validation message and halt footer.
    fn input_bar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.separator();
        let loaded = cx.machine.status != Status::Idle;
        let halted = cx.machine.is_halted();
        let enabled = loaded && !halted;
        let pending = cx.machine.pending_request().cloned();
        let mode = InputMode::from_request(pending.as_ref());
        let waiting = enabled && mode.is_waiting();

        if !cx.machine.input.is_empty() {
            let key = (cx.machine.input.len(), cx.machine.stats.instructions);
            if self.buffered.as_ref().is_none_or(|(k, _, _)| *k != key) {
                let pending = cx.machine.input.pending();
                let shown = input::visible_input(&truncate_chars(&pending, BUFFERED_SHOWN));
                self.buffered = Some((key, shown, pending.matches('\n').count()));
            }
            let (_, shown, lines) = self.buffered.clone().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Buffered input:").small().color(pal.muted));
                let tip = format!(
                    "Typed ahead (or pasted / loaded) but not yet read by the program: {lines} line{}. \
                     Enter is shown as a return arrow.",
                    if lines == 1 { "" } else { "s" }
                );
                ui.label(RichText::new(shown).monospace()).on_hover_text(tip);
                if ui.small_button("Discard").on_hover_text("Throw away the buffered input").clicked() {
                    cx.machine.input.clear();
                }
            });
        } else {
            self.buffered = None;
        }

        let prompt = pending.as_ref().filter(|r| r.is_console()).map(|r| r.prompt());
        let input_id = Self::input_id();
        let mut submit: Option<String> = None;
        // A paste of several lines queues them all (a single-line edit would
        // turn the line breaks into spaces).
        if enabled
            && ui.memory(|m| m.has_focus(input_id))
            && let Some(pasted) = take_multiline_paste(ui)
        {
            let cursor = egui::TextEdit::load_state(ui.ctx(), input_id)
                .and_then(|s| s.cursor.char_range())
                .map(|r| r.primary.index.0);
            let block = insert_at_char(&self.input, cursor, &pasted);
            match block_submission(mode, &block) {
                Ok(sub) => {
                    submit = Some(sub.text);
                    self.input.clear();
                }
                Err(e) => self.error = Some(format!("The first pasted line: {e}")),
            }
        }
        ui.horizontal(|ui| {
            match (&prompt, waiting) {
                (Some(p), true) => {
                    ui.label(RichText::new(format!("▶ {p}:")).color(pal.info).strong())
                        .on_hover_text("The program is paused in a read syscall until you answer.");
                }
                _ => {
                    ui.label(RichText::new("Input:").color(pal.muted));
                }
            }
            let hint = if !loaded {
                "Assemble a program (F3) to enable input".to_string()
            } else if halted {
                "The program has finished".to_string()
            } else if mode == InputMode::Char {
                "Press a key: it is sent immediately (Enter sends a newline)".to_string()
            } else if waiting {
                format!("{}, then press Enter", prompt.as_deref().unwrap_or("Type a line"))
            } else {
                "Type ahead for the next read, then press Enter".to_string()
            };
            if !enabled {
                // Say why in readable text (a disabled field's hint is drawn very faintly).
                ui.label(RichText::new(hint).color(pal.muted));
                return;
            }
            let send_width = 48.0;
            let edit = egui::TextEdit::singleline(&mut self.input)
                .id(input_id)
                .hint_text(hint)
                .font(TextStyle::Monospace)
                .desired_width((ui.available_width() - send_width).max(60.0));
            let resp = ui.add_enabled(enabled, edit).on_hover_text(
                "Enter sends the line. Pasting several lines sends each of them, in order, \
                 one per read; Load input… does the same with a file.",
            );
            if resp.changed() {
                self.error = None;
            }
            if waiting && !self.was_waiting {
                resp.request_focus();
            }
            let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let send = ui
                .add_enabled(enabled, egui::Button::new("Send"))
                .on_hover_text("Send the line to the program (same as pressing Enter)")
                .clicked();
            if submit.is_some() {
                resp.request_focus();
            } else if enabled && mode == InputMode::Char && !self.input.is_empty() {
                // read_char takes one key: send it as soon as it is typed.
                let c = self.input.remove(0);
                submit = Some(c.to_string());
            } else if enabled && (entered || send) {
                if mode == InputMode::Char {
                    submit = Some("\n".to_string());
                } else {
                    match input::validate(mode, &self.input) {
                        Ok(()) => submit = Some(std::mem::take(&mut self.input)),
                        Err(e) => self.error = Some(e),
                    }
                }
                resp.request_focus();
            }
        });
        self.was_waiting = waiting;
        if !waiting {
            self.error = None;
        }
        if let Some(text) = submit {
            self.error = None;
            cx.act(Action::SubmitInput(text));
        }

        if let Some(err) = &self.error {
            ui.label(RichText::new(format!("⚠ {err}")).color(pal.error));
        } else if let (InputMode::Str { max_len }, true) = (mode, waiting)
            && let Some(hint) = input::string_length_hint(&self.input, max_len)
        {
            ui.label(RichText::new(hint).small().color(pal.warning));
        }

        if let Status::Halted(halt) = &cx.machine.status {
            let (icon, color) = match halt {
                Halt::Exited { code: 0 } | Halt::DroppedOff { .. } => ("✔", pal.success),
                Halt::Exited { .. } => ("⚠", pal.warning),
                Halt::Error(_) => ("✖", pal.error),
            };
            ui.label(RichText::new(format!("{icon} {halt}")).color(color))
                .on_hover_text("Reset (F12) to run the program again, or step back (F8) to see what led here.");
        }
    }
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
fn block_submission(mode: InputMode, block: &str) -> Result<BlockSubmission, String> {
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

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl ConsolePanel {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::reference::test_support::{Harness, key, text};
    use mips_core::{IoRequest, RuntimeError};

    fn draw(p: &mut ConsolePanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| p.ui(ui, cx)
    }

    fn paste(s: &str) -> egui::Event {
        egui::Event::Paste(s.to_string())
    }

    /// Focus the input line, as a click would.
    fn focus(h: &mut Harness, p: &mut ConsolePanel) {
        h.frame(Vec::new(), |ui, cx| {
            ui.memory_mut(|m| m.request_focus(ConsolePanel::input_id()));
            p.ui(ui, cx);
        });
    }

    #[test]
    fn renders_empty_huge_and_cleared_output() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.frames(2, draw(&mut p));
        for i in 0..20_000 {
            h.machine.console.print(&format!("line {i}\tvalue\n"));
        }
        h.machine.console.print(&"x".repeat(50_000));
        h.frames(2, draw(&mut p));
        assert!(p.lines.row_count() > 20_000);
        h.machine.console.clear();
        h.frames(1, draw(&mut p));
        assert_eq!(p.lines.row_count(), 1);
    }

    #[test]
    fn stepping_back_over_output_does_not_rescan_it() {
        let mut h = Harness::new();
        h.machine.status = Status::Ready;
        let mut p = ConsolePanel::new();
        for i in 0..100_000 {
            h.machine.console.print(&format!("output line {i}\n"));
        }
        h.frames(1, draw(&mut p));
        let (rebuilds, scanned) = (p.lines.rebuilds(), p.lines.scanned());
        // What step-back does to the console: shorten it to an earlier length.
        for _ in 0..50 {
            let len = h.machine.console.len();
            let cut = h.machine.console.text()[..len - 1].rfind('\n').map_or(0, |i| i + 1);
            h.machine.console.truncate(cut);
            h.frames(1, draw(&mut p));
        }
        assert_eq!(p.lines.rebuilds(), rebuilds);
        assert!(p.lines.scanned() - scanned < 5_000, "{} bytes scanned", p.lines.scanned() - scanned);
        assert_eq!(p.lines.row_count(), 100_000 - 50 + 1);
    }

    #[test]
    fn invalid_integers_are_rejected_and_valid_ones_submitted() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        // The input is focused when the read becomes pending.
        h.frames(2, draw(&mut p));
        h.frame(vec![text("4x")], draw(&mut p));
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert!(p.error.as_deref().is_some_and(|e| e.contains("not an integer")), "{:?}", p.error);
        assert!(h.actions.is_empty());
        // Still focused: fix the typo and submit.
        h.frame(vec![key(Key::Backspace)], draw(&mut p));
        h.frame(vec![text("2")], draw(&mut p));
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("42".into())]);
        assert!(p.error.is_none());
        assert!(p.input.is_empty());
    }

    #[test]
    fn read_char_sends_each_key_immediately() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadChar);
        h.frames(2, draw(&mut p));
        h.frame(vec![text("ab")], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("a".into())]);
        assert_eq!(p.input, "b");
        // Enter on an empty line sends a newline character.
        p.input.clear();
        h.actions.clear();
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("\n".into())]);
    }

    #[test]
    fn buffered_input_is_shown_and_refreshed() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::Ready;
        h.machine.input.push("5\n");
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains("5↵"), "{}", h.painted());
        // Discarded, then other input of the same length.
        h.machine.input.clear();
        h.frames(1, draw(&mut p));
        h.machine.input.push("7\n");
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains("7↵") && !h.painted().contains("5↵"), "{}", h.painted());
        // A long buffer shows only its start.
        h.machine.input.push(&"x\n".repeat(10_000));
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains('…'), "{}", h.painted());
    }

    #[test]
    fn type_ahead_while_running_is_not_validated() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::Ready;
        h.machine.input.push("12\n");
        h.frames(1, draw(&mut p));
        p.input = "hello".into();
        focus(&mut h, &mut p);
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("hello".into())]);
    }

    #[test]
    fn pasting_several_lines_queues_each_of_them() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        h.frames(2, draw(&mut p));
        // Windows line ends; the trailing line break adds no empty line.
        h.frame(vec![paste("5\r\n3\r\n")], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("5\n3".into())]);
        assert!(p.input.is_empty() && p.error.is_none());
        // Fed through the shell's rule, the buffer holds one line per read.
        let submitted = match &h.actions[0] {
            Action::SubmitInput(t) => t.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(files::input_for_request(Some(&IoRequest::ReadInt), &submitted), "5\n3\n");

        // What was already typed joins the first pasted line.
        h.actions.clear();
        h.frame(vec![text("1")], draw(&mut p));
        h.frame(vec![paste("2\n7")], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("12\n7".into())]);

        // An invalid first line is refused as a whole.
        h.actions.clear();
        h.frame(vec![paste("abc\n4\n")], draw(&mut p));
        assert!(h.actions.is_empty());
        assert!(p.error.as_deref().is_some_and(|e| e.starts_with("The first pasted line") && e.contains("integer")));
        // A single-line paste is ordinary typing.
        h.frame(vec![paste("8")], draw(&mut p));
        assert!(h.actions.is_empty());
        assert_eq!(p.input, "8");
    }

    #[test]
    fn pasting_while_read_char_waits_queues_the_characters_and_newlines() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadChar);
        h.frames(2, draw(&mut p));
        h.frame(vec![paste("ab\ncd")], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("ab\ncd\n".into())]);
        assert_eq!(files::input_for_request(Some(&IoRequest::ReadChar), "ab\ncd\n"), "ab\ncd\n");
    }

    #[test]
    fn block_submissions() {
        let ok = |mode, s: &str| block_submission(mode, s).unwrap();
        assert_eq!(ok(InputMode::TypeAhead, "a\nb"), BlockSubmission { text: "a\nb".into(), lines: 2 });
        assert_eq!(
            ok(InputMode::Str { max_len: 10 }, "a\r\n\r\nb\r"),
            BlockSubmission { text: "a\n\nb".into(), lines: 3 }
        );
        assert_eq!(ok(InputMode::Char, "x\n"), BlockSubmission { text: "x\n".into(), lines: 1 });
        assert_eq!(
            ok(InputMode::Float, "1.5\nnot checked"),
            BlockSubmission { text: "1.5\nnot checked".into(), lines: 2 }
        );
        assert!(block_submission(InputMode::Double, "x\n1").unwrap_err().contains("not a number"));
        assert_eq!(insert_at_char("aé|b", Some(2), "X"), "aéX|b");
        assert_eq!(insert_at_char("ab", None, "X"), "abX");
        assert_eq!(insert_at_char("ab", Some(9), "X"), "abX");
        assert_eq!(truncate_chars("abcdef", 3), "abc…");
        assert_eq!(truncate_chars("ab", 3), "ab");
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mips-gui-console-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loading_an_input_file_queues_its_lines() {
        let dir = temp_dir("load");
        let path = dir.join("input.txt");
        std::fs::write(&path, b"\xEF\xBB\xBF7\r\n35\r\nAda Lovelace\r\n").unwrap();
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        h.frames(1, draw(&mut p));
        h.frame(Vec::new(), |ui, cx| p.load_input(ui, cx, &path));
        assert_eq!(h.actions, vec![Action::SubmitInput("7\n35\nAda Lovelace".into())]);
        assert!(h.log.entries.last().unwrap().text.contains("Queued 3 lines of input from input.txt"));
        assert_eq!(p.input_file.as_deref(), Some(path.as_path()));
        // The reload button is offered.
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains("⟳ input.txt"), "{}", h.painted());

        // A first line that does not answer the waiting read is refused.
        std::fs::write(&path, "seven\n").unwrap();
        h.actions.clear();
        h.frame(Vec::new(), |ui, cx| p.load_input(ui, cx, &path));
        assert!(h.actions.is_empty());
        assert!(p.error.as_deref().unwrap().contains("first line of input.txt"));

        // Characters a program cannot read as bytes are counted.
        std::fs::write(&path, "€uro\n").unwrap();
        h.machine.status = Status::Ready;
        h.frame(Vec::new(), |ui, cx| p.load_input(ui, cx, &path));
        assert!(h.log.entries.last().unwrap().text.contains("1 character outside Latin-1"));

        // Not while a dialog (syscalls 50-59) waits for its answer.
        h.actions.clear();
        h.machine.status = Status::WaitingForInput(IoRequest::InputInt { message: "Age?".into() });
        h.frame(Vec::new(), |ui, cx| p.load_input(ui, cx, &path));
        assert!(h.actions.is_empty());
        assert!(p.notice.as_ref().unwrap().text.contains("dialog window"));
        h.machine.status = Status::Ready;

        // Missing files are reported.
        h.frame(Vec::new(), |ui, cx| p.load_input(ui, cx, &dir.join("missing.txt")));
        assert!(h.log.entries.last().unwrap().text.contains("does not exist"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saving_writes_the_output() {
        let dir = temp_dir("save");
        let path = dir.join("hello_output.txt");
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.console.print("Hello, world!\nüber 42\n");
        h.frame(Vec::new(), |ui, cx| p.save_output(ui, cx, &path));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Hello, world!\nüber 42\n");
        assert_eq!(h.log.entries.last().unwrap().kind, LogKind::Success);
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains("Console output saved to hello_output.txt."), "{}", h.painted());
        // A folder that does not exist.
        h.frame(Vec::new(), |ui, cx| p.save_output(ui, cx, &dir.join("no").join("x.txt")));
        assert_eq!(h.log.entries.last().unwrap().kind, LogKind::Error);
        assert_eq!(output_file_name("hello.asm"), "hello_output.txt");
        assert_eq!(output_file_name(""), "program_output.txt");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn halted_programs_show_the_halt_status() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        for halt in [
            Halt::Exited { code: 0 },
            Halt::Exited { code: 3 },
            Halt::DroppedOff { pc: 0x0040_0010 },
            Halt::Error(RuntimeError { pc: 0x0040_0000, cause: None, bad_addr: None, message: "boom".into() }),
        ] {
            h.machine.status = Status::Halted(halt);
            h.frames(1, draw(&mut p));
        }
        // Typing (or pasting) is impossible once halted.
        h.frame(vec![text("x"), key(Key::Enter), paste("1\n2\n")], draw(&mut p));
        assert!(h.actions.is_empty());
    }
}

/// The drawer summary (RB §9.7).
#[cfg(test)]
mod summary_tests {
    use super::*;
    use crate::panels::testing::TestCtx;
    use mips_core::{IoRequest, RuntimeError};

    fn summary(t: &mut TestCtx) -> ConsoleSummary {
        ConsolePanel::new().summary(&t.cx())
    }

    #[test]
    fn reports_the_last_line_and_what_input_waits_for() {
        let mut t = TestCtx::new();
        assert_eq!(
            summary(&mut t),
            ConsoleSummary { last_line: String::new(), input_note: "no program loaded".into(), waiting: false }
        );
        t.machine.status = Status::Ready;
        t.machine.console.print("Factorial\nEnter n (0–12): 2\n\n");
        let s = summary(&mut t);
        assert_eq!(
            (s.last_line.as_str(), s.input_note.as_str(), s.waiting),
            ("Enter n (0–12): 2", "nothing waiting", false)
        );
        t.machine.console.print("Enter n (0–12): ");
        t.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        let s = summary(&mut t);
        assert_eq!(
            (s.last_line.as_str(), s.input_note.as_str(), s.waiting),
            ("Enter n (0–12): ", "read_int waiting", true)
        );
        t.machine.status = Status::WaitingForInput(IoRequest::ReadString { max_len: 8 });
        assert_eq!(summary(&mut t).input_note, "read_string waiting");
        // A dialog is answered in its own window, not in the console.
        t.machine.status = Status::WaitingForInput(IoRequest::Confirm { message: "Go on?".into() });
        let s = summary(&mut t);
        assert_eq!((s.input_note.as_str(), s.waiting), ("answer the dialog window first", false));
        t.machine.status = Status::Ready;
        t.machine.input.push("42\n");
        assert_eq!(summary(&mut t).input_note, "input queued for the next read");
        t.machine.status = Status::Halted(Halt::Exited { code: 0 });
        assert_eq!(summary(&mut t).input_note, "program finished");
        let error = RuntimeError { pc: 0, cause: None, bad_addr: None, message: "x".into() };
        t.machine.status = Status::Halted(Halt::Error(error));
        assert_eq!(summary(&mut t).input_note, "program stopped");
    }

    #[test]
    fn a_long_last_line_keeps_its_end() {
        assert_eq!(last_line("a\tb"), format!("a{}b", " ".repeat(lines::TAB_WIDTH - 1)));
        assert_eq!(last_line("one\r\ntwo\r\n"), "two");
        let long = format!("start{}end", "x".repeat(1_000));
        let shown = last_line(&long);
        assert_eq!(shown.chars().count(), SUMMARY_CHARS);
        assert!(shown.starts_with('…') && shown.ends_with("xxend"), "{shown}");
    }

    #[test]
    fn summary_glyphs_are_drawable() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let missing = crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, "…");
        assert!(missing.iter().all(|&ch| crate::wb::icons::glyph_icon(ch).is_some()), "{missing:?}");
    }
}
