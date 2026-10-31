//! The Settings window (WN §5): a 900 × 700 modal with a nav column of five
//! pages (Machine, Program arguments, Assembler, Editor, Display) and their
//! rows. It edits [`Settings`] in place; the app shell notices what changed
//! at the end of the frame and applies it.
//!
//! * Opening: [`SettingsUi::open`] on a page and an option (the row is
//!   scrolled into view and flashes); reopening without a page shows the last
//!   page of this session. Esc and ✕ close it; the backdrop does not.
//! * The window lies inside the workspace, below the header (R25), and
//!   shrinks to fit (960 × 600); its content scrolls.
//! * Restore defaults keeps the recent files and the welcome toggle and pushes
//!   an Undo card holding the previous settings.
//! * Previews: the reassembly notice (Machine), the argv table (Program
//!   arguments), the pseudo-off hover preview (Assembler), the code preview
//!   (Editor) and the theme cards (Display) live in [`preview`].

pub mod preview;
pub mod widgets;

use crate::appearance::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::dialogs::WindowCtx;
use crate::format::NumFormat;
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind, UndoToken};
#[cfg(test)]
use crate::settings::ThemeChoice;
use crate::settings::{Settings, SettingsFocus, SettingsPage};
use crate::theme::palette;
use crate::wb::input::{Field, FieldState};
use crate::wb::text::{self, Weight};
use crate::wb::window::{self, CloseReason, ModalSpec, Scrim};
use crate::wb::{Role, TypeRole, chip, menu, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Align, Color32, Id, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use mips_core::Program;
use preview::PseudoUse;
use std::sync::{Arc, Weak};
use widgets::{RowCx, row};

/// Theme choices with labels, in card order.
#[cfg(test)]
pub const THEMES: [(ThemeChoice, &str); 4] = preview::CARDS;

/// Largest step-back history the settings allow (about 0.75 GB when full).
pub const MAX_HISTORY_LIMIT: usize = 1_000_000;

/// Memory use of the undo history per remembered step, in bytes: a step
/// record with its memory journal is about 750 B (R17).
const HISTORY_BYTES_PER_STEP: f64 = 750.0;

/// `"about 38 MB"`: the estimated memory of a full history of `limit` steps.
pub fn history_memory_text(limit: usize) -> String {
    let mb = limit as f64 * HISTORY_BYTES_PER_STEP / 1e6;
    if limit == 0 {
        "no memory".to_string()
    } else if mb < 1.0 {
        format!("about {:.0} KB", (mb * 1000.0).max(1.0))
    } else if mb < 10.0 {
        format!("about {mb:.1} MB")
    } else {
        format!("about {mb:.0} MB")
    }
}

/// Hover text of the history limit, with the memory it needs.
fn history_hint(limit: usize) -> String {
    format!(
        "How many instructions Step Back (F8) can undo. 0 turns undo off (slightly faster). Each step \
         remembered takes about 0.75 KB, so {} steps use {} once the history is full (at most {} steps).",
        crate::run_loop::group_thousands(limit as u64),
        history_memory_text(limit),
        crate::run_loop::group_thousands(MAX_HISTORY_LIMIT as u64)
    )
}

/// The help line of Step-back history (WN §5.1, R17).
pub fn history_help(limit: usize) -> String {
    if limit == 0 {
        return "0 turns Back off. About 0.75 KB per step.".to_string();
    }
    let mem = history_memory_text(limit);
    format!("0 turns Back off. About 0.75 KB per step — ≈ {} at this size.", mem.trim_start_matches("about "))
}

/// Reset everything except the recent-files list (and the welcome toggle).
pub fn restore_defaults(settings: &mut Settings) {
    let recent = std::mem::take(&mut settings.recent_files);
    let welcome = settings.show_welcome;
    *settings = Settings::default();
    settings.recent_files = recent;
    settings.show_welcome = welcome;
}

/// The title of the Undo card Restore defaults pushes.
pub const RESTORED_TITLE: &str = "Settings restored to defaults";

/// The subtitle next to the window title.
pub const SUBTITLE: &str = "changes apply immediately and are remembered";

/// The pages in nav order, with their names.
pub const PAGES: [(SettingsPage, &str); 5] = [
    (SettingsPage::Machine, "Machine"),
    (SettingsPage::ProgramArguments, "Program arguments"),
    (SettingsPage::Assembler, "Assembler"),
    (SettingsPage::Editor, "Editor"),
    (SettingsPage::Display, "Display"),
];

/// One row of the window: the [`Settings`] fields it edits are
/// [`SettingsField::keys`], and every user-facing field is on exactly one
/// page ([`page_fields`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsField {
    DelaySlots,
    StartAtMain,
    SelfModifyingCode,
    RandomSeed,
    HistoryLimit,
    TraceCapacity,
    FileIo,
    EchoInput,
    ClearConsoleOnReset,
    KeyQueueCap,
    ProgramArgs,
    AllowPseudo,
    AutoAssemble,
    LiveCheck,
    LintHints,
    ShowTextAfterAssemble,
    ClearLogOnAssemble,
    FontSize,
    CodeFontSize,
    TabWidth,
    ShowLineNumbers,
    ListingShowExpansions,
    Theme,
    RegNames,
    HighlightChanges,
    RegFormat,
    MemFormat,
    ShowWelcome,
}

impl SettingsField {
    /// The `Settings` fields (`machine.*` for `MachineConfig`) the row edits.
    #[cfg(test)]
    pub fn keys(self) -> &'static [&'static str] {
        use SettingsField as F;
        match self {
            F::DelaySlots => &["machine.delay_slots"],
            F::StartAtMain => &["machine.start_at_main"],
            F::SelfModifyingCode => &["machine.self_modifying_code"],
            F::RandomSeed => &["machine.random_seed"],
            F::HistoryLimit => &["machine.history_limit"],
            F::TraceCapacity => &["machine.trace_capacity"],
            F::FileIo => &["machine.file_io"],
            F::EchoInput => &["machine.echo_input"],
            F::ClearConsoleOnReset => &["clear_console_on_reset"],
            F::KeyQueueCap => &["machine.key_queue_cap"],
            F::ProgramArgs => &["machine.program_args"],
            F::AllowPseudo => &["allow_pseudo"],
            F::AutoAssemble => &["auto_assemble"],
            F::LiveCheck => &["live_check"],
            F::LintHints => &["lint_hints"],
            F::ShowTextAfterAssemble => &["show_text_after_assemble"],
            F::ClearLogOnAssemble => &["clear_log_on_assemble"],
            F::FontSize => &["font_size"],
            F::CodeFontSize => &["code_font_size"],
            F::TabWidth => &["tab_width"],
            F::ShowLineNumbers => &["show_line_numbers"],
            F::ListingShowExpansions => &["listing_show_expansions"],
            F::Theme => &["theme", "phosphor"],
            F::RegNames => &["reg_names"],
            F::HighlightChanges => &["highlight_changes"],
            F::RegFormat => &["reg_format"],
            F::MemFormat => &["mem_format"],
            F::ShowWelcome => &["show_welcome"],
        }
    }

    /// The option a banner or link can open the window at, if any.
    pub fn focus(self) -> Option<SettingsFocus> {
        use SettingsField as F;
        use SettingsFocus as S;
        Some(match self {
            F::DelaySlots => S::DelaySlots,
            F::StartAtMain => S::StartAtMain,
            F::SelfModifyingCode => S::SelfModifyingCode,
            F::RandomSeed => S::RandomSeed,
            F::HistoryLimit => S::StepBackHistory,
            F::TraceCapacity => S::PipelineTrace,
            F::FileIo => S::FileIo,
            F::EchoInput => S::EchoInput,
            F::KeyQueueCap => S::KeyQueueCap,
            F::ProgramArgs => S::ProgramArguments,
            F::AllowPseudo => S::AllowPseudo,
            F::AutoAssemble => S::AutoAssemble,
            F::LiveCheck => S::LiveCheck,
            F::LintHints => S::LintHints,
            F::ShowTextAfterAssemble => S::ShowTextAfterAssemble,
            F::ClearLogOnAssemble => S::ClearLogOnAssemble,
            F::FontSize => S::TextSize,
            F::CodeFontSize => S::CodeSize,
            F::TabWidth => S::TabWidth,
            F::ShowLineNumbers => S::LineNumbers,
            F::Theme => S::Theme,
            F::RegNames => S::RegNames,
            F::HighlightChanges => S::HighlightChanges,
            F::RegFormat => S::RegisterFormat,
            F::MemFormat => S::MemoryFormat,
            F::ShowWelcome => S::ShowWelcome,
            F::ClearConsoleOnReset | F::ListingShowExpansions => return None,
        })
    }
}

/// The rows of a page, in the order they are drawn.
#[cfg(test)]
pub fn page_fields(page: SettingsPage) -> &'static [SettingsField] {
    use SettingsField as F;
    match page {
        SettingsPage::Machine => &[
            F::DelaySlots,
            F::StartAtMain,
            F::SelfModifyingCode,
            F::RandomSeed,
            F::HistoryLimit,
            F::TraceCapacity,
            F::FileIo,
            F::EchoInput,
            F::ClearConsoleOnReset,
            F::KeyQueueCap,
        ],
        SettingsPage::ProgramArguments => &[F::ProgramArgs],
        SettingsPage::Assembler => &[
            F::AllowPseudo,
            F::AutoAssemble,
            F::LiveCheck,
            F::LintHints,
            F::ShowTextAfterAssemble,
            F::ClearLogOnAssemble,
        ],
        SettingsPage::Editor => {
            &[F::FontSize, F::CodeFontSize, F::TabWidth, F::ShowLineNumbers, F::ListingShowExpansions]
        }
        SettingsPage::Display => {
            &[F::Theme, F::RegNames, F::HighlightChanges, F::RegFormat, F::MemFormat, F::ShowWelcome]
        }
    }
}

/// The settings window's context: what the loaded program started with.
#[derive(Clone, Debug, Default)]
pub struct LoadedState<'a> {
    /// Program arguments the loaded program received at its last load/reset
    /// (`None`: no program loaded).
    pub program_args: Option<&'a [String]>,
    /// Why the program was last reassembled by a settings change, if it was.
    pub last_reassemble_reason: Option<String>,
}

/// What the settings window remembers between frames.
#[derive(Clone, Debug, Default)]
pub struct SettingsUi {
    /// The window is shown.
    pub open: bool,
    /// The page shown (and, while closed, the last page of this session).
    pub page: Option<SettingsPage>,
    /// The option to scroll to and highlight.
    pub focus: Option<SettingsFocus>,
    /// The program-arguments line as typed (with the user's own quoting).
    args_text: String,
    /// The arguments `args_text` was last split into (or built from).
    args_shown: Vec<String>,
    /// The focused row still has to be revealed (scrolled to, flashed).
    reveal_pending: bool,
    /// When the focused row's flash ends (egui time).
    flash_until: f64,
    /// The rows of the last frame (rects, hover).
    rows: RowCx,
    /// The last fixed random seed, shown greyed while the seed is off.
    last_seed: Option<u64>,
    /// Why the program was re-assembled while the window was open, and the
    /// page of that setting (shown until the window closes).
    reassembled: Option<(SettingsPage, String)>,
    /// The pseudo-instruction use of the loaded program, by program.
    pseudo: Option<(Weak<Program>, PseudoUse)>,
    /// The window's body rect last frame (below the title bar).
    body_rect: Option<Rect>,
}

impl SettingsUi {
    /// Open the window, optionally on a page and at an option; without
    /// either, on the last page of this session (Machine at first).
    pub fn open(&mut self, page: Option<SettingsPage>, focus: Option<SettingsFocus>) {
        self.open = true;
        self.page = page.or(focus.map(SettingsFocus::page)).or(self.page).or(Some(SettingsPage::Machine));
        self.focus = focus;
        self.reveal_pending = focus.is_some();
    }

    /// Close the window (it remembers its page).
    fn close(&mut self) {
        self.open = false;
        self.focus = None;
        self.reveal_pending = false;
        self.reassembled = None;
        self.rows = RowCx::default();
    }

    /// Draw the window while open.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) {
        if !self.open {
            return;
        }
        let page = *self.page.get_or_insert(SettingsPage::Machine);
        if self.reveal_pending {
            self.flash_until = wcx.now + widgets::FLASH_SECONDS;
            self.rows.scroll = 6;
            self.reveal_pending = false;
        }
        self.rows.focus = self.focus;
        self.rows.flash = ((self.flash_until - wcx.now) / widgets::FLASH_SECONDS).clamp(0.0, 1.0) as f32;
        if self.rows.flash > 0.0 {
            ctx.request_repaint();
        }
        self.rows.rects.clear();
        self.rows.prev_hovered = self.rows.hovered.take();
        let before = Reassembling::of(wcx.settings);
        let spec = ModalSpec {
            id: Id::new("mips-settings-window"),
            title: "Settings",
            subtitle: Some(SUBTITLE),
            size: window_size(ctx, wcx.workspace),
            scrim: Scrim::Normal,
            caption_above: None,
            close_on_backdrop: false,
            title_h: window::MODAL_TITLE_H,
            // Its dropdown chips open egui popups, which egui draws at
            // Foreground: the window stays on that layer, which is above the
            // toast layer (Middle, R43, R72).
            order: egui::Order::Foreground,
            close_button: true,
            auto_height: false,
        };
        let (_, reason) = window::modal(ctx, spec, |_| {}, |ui| self.body(ui, page, wcx));
        if let Some(note) = before.change(&Reassembling::of(wcx.settings))
            && wcx.machine.program.is_some()
        {
            self.reassembled = Some(note);
        }
        if reason != CloseReason::None {
            self.close();
        }
    }

    /// The nav column and the page.
    fn body(&mut self, ui: &mut Ui, page: SettingsPage, wcx: &mut WindowCtx) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let full = ui.max_rect();
        self.body_rect = Some(full);
        let nav = Rect::from_min_max(full.min, pos2(full.left() + widgets::nav_width(ui, &PAGES), full.bottom()));
        ui.painter().vline(nav.right() - 0.5, nav.y_range(), Stroke::new(1.0, p.cell_border));
        let items = Rect::from_min_max(nav.min, pos2(nav.right() - 1.0, nav.bottom()));
        let mut shown = page;
        if let Some(picked) = widgets::nav_items(ui, items, &PAGES, page) {
            shown = picked;
            self.page = Some(picked);
            self.focus = None;
            self.rows.focus = None;
        }
        self.restore_link(ui, nav, wcx);

        let content = Rect::from_min_max(pos2(nav.right(), full.top()), full.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(content.intersect(ui.clip_rect()));
        let [pad_x, pad_y] = widgets::CONTENT_PAD.map(|v| (v * s).round() as i8);
        egui::ScrollArea::vertical().id_salt("mips-settings-content").auto_shrink([false, false]).animated(false).show(
            &mut child,
            |ui| {
                egui::Frame::NONE.inner_margin(Margin::symmetric(pad_x, pad_y)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    match shown {
                        SettingsPage::Machine => self.machine_page(ui, wcx),
                        SettingsPage::ProgramArguments => self.args_page(ui, wcx),
                        SettingsPage::Assembler => self.assembler_page(ui, wcx),
                        SettingsPage::Editor => self.editor_page(ui, wcx.settings),
                        SettingsPage::Display => self.display_page(ui, wcx.settings),
                    }
                });
            },
        );
    }

    /// "Restore defaults", pinned 18 px above the nav's bottom: resets the
    /// settings and pushes an Undo card with the previous ones.
    fn restore_link(&mut self, ui: &mut Ui, nav: Rect, wcx: &mut WindowCtx) {
        let s = metrics(ui).s;
        let h = text::row_height(ui, TypeRole::Body) + 4.0;
        let at = Rect::from_min_max(
            pos2(nav.left() + widgets::NAV_PAD_X * s, nav.bottom() - 18.0 * s - h),
            pos2(nav.right() - 4.0, nav.bottom() - 18.0 * s),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Center)));
        let clicked = crate::wb::button::link(&mut child, "Restore defaults")
            .on_hover_text("Reset every setting to its default value (your recent files are kept).")
            .clicked();
        if clicked {
            let previous = wcx.settings.clone();
            restore_defaults(wcx.settings);
            let undo = NoticeAction::Undo(UndoToken::Settings(Box::new(previous)));
            wcx.notifier.push(wcx.now, NoticeBuilder::new(NoticeKind::Info, RESTORED_TITLE).toast().action(undo));
        }
    }

    /// The reassembly notice of `page`, when one of its settings re-assembled
    /// the program while the window was open.
    fn reassembled_notice(&self, ui: &mut Ui, page: SettingsPage, wcx: &WindowCtx) {
        let shell = wcx.loaded.last_reassemble_reason.clone().map(|r| (SettingsPage::Machine, r));
        if let Some((at, reason)) = shell.or_else(|| self.reassembled.clone())
            && at == page
        {
            let bold = format!("{}.", reason.trim_end_matches('.'));
            widgets::notice(
                ui,
                Role::Hi,
                Some(&bold),
                "The program was re-assembled and reset so it runs under the new rule.",
            );
            ui.add_space(widgets::GROUP_GAP * metrics(ui).s);
        }
    }

    // ------------------------------------------------------------ Machine

    fn machine_page(&mut self, ui: &mut Ui, wcx: &mut WindowCtx) {
        use SettingsField as F;
        self.reassembled_notice(ui, SettingsPage::Machine, wcx);
        let s = &mut *wcx.settings;
        let rc = &mut self.rows;
        widgets::group(ui, "Execution", true);
        if row(
            ui,
            rc,
            F::DelaySlots,
            "Branch delay slots",
            "The instruction after a branch or jump always runs, like real MIPS. Off by default, as in MARS. \
             Changing it reassembles the program.",
            "Real MIPS hardware always executes the instruction after a branch or jump (the 'delay slot'). \
             Off by default, as in MARS. Changing it reassembles the program.",
            Some(s.machine.delay_slots),
            |_| {},
        )
        .toggled
        {
            s.machine.delay_slots = !s.machine.delay_slots;
        }
        if row(
            ui,
            rc,
            F::StartAtMain,
            "Start at main",
            "Begin at the main label instead of the first line of .text.",
            "When on, execution starts at the label 'main' if the program defines it; otherwise at the first \
             instruction of .text.",
            Some(s.machine.start_at_main),
            |_| {},
        )
        .toggled
        {
            s.machine.start_at_main = !s.machine.start_at_main;
        }
        if row(
            ui,
            rc,
            F::SelfModifyingCode,
            "Allow self-modifying code",
            "Let the program store into .text (otherwise that’s an error).",
            "Let the program overwrite its own instructions (normally an address error).",
            Some(s.machine.self_modifying_code),
            |_| {},
        )
        .toggled
        {
            s.machine.self_modifying_code = !s.machine.self_modifying_code;
        }
        if let Some(seed) = s.machine.random_seed {
            self.last_seed = Some(seed);
        }
        let last_seed = self.last_seed.unwrap_or(1);
        let fixed = s.machine.random_seed.is_some();
        let seed = &mut s.machine.random_seed;
        if row(
            ui,
            rc,
            F::RandomSeed,
            "Fixed random seed",
            "Random syscalls give the same numbers every run.",
            "With a fixed seed the random syscalls (40-44) produce the same sequence every run, which makes \
             debugging repeatable. Otherwise they are seeded from the clock.",
            Some(fixed),
            |ui| match seed {
                Some(seed) => {
                    widgets::value_chip(ui, egui::DragValue::new(seed).range(0..=4_000_000_000u64).prefix("seed "));
                }
                None => {
                    let color = palette(ui).disabled;
                    widgets::static_chip(ui, &format!("seed {last_seed}"), color)
                        .on_hover_text("Turn on Fixed random seed to choose the seed.");
                }
            },
        )
        .toggled
        {
            *seed = if fixed { None } else { Some(last_seed) };
        }

        widgets::group(ui, "History", false);
        let limit = s.machine.history_limit;
        row(ui, rc, F::HistoryLimit, "Step-back history", &history_help(limit), &history_hint(limit), None, |ui| {
            let drag = egui::DragValue::new(&mut s.machine.history_limit)
                .range(0..=MAX_HISTORY_LIMIT)
                .speed(1000.0)
                .custom_formatter(|v, _| format!("{} steps", crate::run_loop::group_thousands(v as u64)))
                .custom_parser(parse_count);
            widgets::value_chip(ui, drag).on_hover_text(history_hint(limit));
        });
        row(
            ui,
            rc,
            F::TraceCapacity,
            "Pipeline trace",
            "Executed instructions the Pipeline tab keeps (0–100,000).",
            "How many recently executed instructions are kept for the Pipeline view.",
            None,
            |ui| {
                let drag = egui::DragValue::new(&mut s.machine.trace_capacity)
                    .range(0..=100_000)
                    .speed(10.0)
                    .custom_formatter(|v, _| crate::run_loop::group_thousands(v as u64))
                    .custom_parser(parse_count);
                widgets::value_chip(ui, drag);
            },
        );

        widgets::group(ui, "Input & output", false);
        if row(
            ui,
            rc,
            F::FileIo,
            "File syscalls (13–16)",
            "Let programs open, read and write files on this computer.",
            "When off, open (13) always fails with -1. Relative paths are relative to the folder of the saved \
             source file; for a program that was never saved (e.g. one opened from File > Examples) they are \
             relative to the simulator's working directory.",
            Some(s.machine.file_io),
            |_| {},
        )
        .toggled
        {
            s.machine.file_io = !s.machine.file_io;
        }
        if row(
            ui,
            rc,
            F::EchoInput,
            "Echo input in the console",
            "Show what you type for read syscalls in the output.",
            "Copies what the program reads into the console, so the transcript shows your input.",
            Some(s.machine.echo_input),
            |_| {},
        )
        .toggled
        {
            s.machine.echo_input = !s.machine.echo_input;
        }
        if row(
            ui,
            rc,
            F::ClearConsoleOnReset,
            "Clear the console on Reset",
            "",
            "When off, console output from earlier runs is kept when you press Reset (F12).",
            Some(s.clear_console_on_reset),
            |_| {},
        )
        .toggled
        {
            s.clear_console_on_reset = !s.clear_console_on_reset;
        }
        let capped = s.machine.key_queue_cap.is_some();
        if row(
            ui,
            rc,
            F::KeyQueueCap,
            "Limit the keyboard queue to 16 keys",
            "Real hardware drops keys when the program reads too slowly. Off: every key waits its turn.",
            "With the limit on, keys typed while 16 are already waiting are lost, and the Devices tab counts \
             them (RX overrun).",
            Some(capped),
            |_| {},
        )
        .toggled
        {
            s.machine.key_queue_cap = if capped { None } else { Some(mips_core::mmio::Devices::KEY_QUEUE_CAP) };
        }
    }

    // ------------------------------------------------------------ Program arguments

    fn args_page(&mut self, ui: &mut Ui, wcx: &mut WindowCtx) {
        let p = palette(ui);
        let m = metrics(ui);
        let gap = 10.0 * m.s;
        let s = &mut *wcx.settings;
        self.sync_args(&s.machine.program_args);
        let rect = ui.max_rect();
        self.rows.reveal(ui, SettingsField::ProgramArgs, Rect::from_min_size(rect.min, vec2(rect.width(), 1.0)));

        // Intro (13/19, `body`), with $a0 and $a1 in bold.
        let body = text::format(ui, TypeRole::Body13, p.body);
        let bold = text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::Bold), TypeRole::Body13, p.body);
        let runs = [
            ("Given to the program like a command line. Before main runs, ", body.clone()),
            ("$a0", bold.clone()),
            (" = argc and ", body.clone()),
            ("$a1", bold),
            (" = the address of argv (an array of string pointers on the stack).", body),
        ];
        let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(ui.available_width()));
        let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), r.min, p.body);
        ui.add_space(gap);

        let label =
            text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::SemiBold), TypeRole::Body13, p.ink);
        let laid = text::layout_glyphs(ui.ctx(), &[("Arguments", label)], TextWrapping::no_max_width());
        let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), r.min, p.ink);
        ui.add_space(gap);

        let split = crate::args::split_args(&self.args_text);
        let state = if split.is_err() { FieldState::Error } else { FieldState::Normal };
        let field = Field {
            text: &mut self.args_text,
            id_salt: Id::new("mips-settings-args"),
            width: None,
            hint: "e.g. data.txt 10 \"two words\"",
            state,
            role: TypeRole::Input,
        };
        let response = crate::wb::input::text_field_h(ui, field, 34.0).on_hover_text(ARGS_HINT);
        if self.rows.focus == Some(SettingsFocus::ProgramArguments) && self.rows.flash >= 0.99 {
            response.request_focus();
        }
        let split = crate::args::split_args(&self.args_text);
        if response.changed()
            && let Ok(args) = &split
        {
            s.machine.program_args = args.clone();
            self.args_shown = args.clone();
        }
        if let Err(e) = &split {
            ui.add_space(gap);
            let message = format!("✕ {e}");
            ui.scope(|ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                text::label_with_glyphs(ui, TypeRole::Body, &message, p.error);
            });
        }
        ui.add_space(gap + 6.0 * m.s);
        let title =
            if split.is_err() { "How the program will see them (last valid)" } else { "How the program will see them" };
        widgets::caps_caption(ui, title);
        ui.add_space(4.0 * m.s);
        preview::argv_table(ui, &preview::argv_rows(&s.machine.program_args));
        if s.machine.program_args.is_empty() {
            ui.add_space(6.0 * m.s);
            text::label_with_glyphs(ui, TypeRole::Ui, "No arguments: $a0 and $a1 start at 0.", p.muted);
        }
        if let Some(started) = wcx.loaded.program_args
            && started != s.machine.program_args.as_slice()
        {
            ui.add_space(gap);
            let first = started.first().map_or("none", String::as_str);
            widgets::notice(
                ui,
                Role::Hi,
                None,
                &format!(
                    "The program now loaded started with different arguments ({first}). Reset (F12) to run it \
                     with these."
                ),
            );
        }
    }

    /// Keep the typed line when it still describes `args`; otherwise (the
    /// arguments were changed elsewhere, e.g. by Restore defaults) show `args`.
    fn sync_args(&mut self, args: &[String]) {
        if self.args_shown != args {
            self.args_text = crate::args::join_args(args);
            self.args_shown = args.to_vec();
        }
    }

    // ------------------------------------------------------------ Assembler

    fn assembler_page(&mut self, ui: &mut Ui, wcx: &mut WindowCtx) {
        use SettingsField as F;
        self.reassembled_notice(ui, SettingsPage::Assembler, wcx);
        // Before switching pseudo-instructions off: what would break (shown
        // under the row while the pointer is on it; its tooltip gives way).
        let preview = match &wcx.machine.program {
            Some(program) if wcx.settings.allow_pseudo => {
                let program = program.clone();
                Some(preview::pseudo_preview_text(&self.pseudo_use(&program), wcx.file_label))
            }
            _ => None,
        };
        let previewing = preview.is_some() && self.rows.prev_hovered == Some(F::AllowPseudo);
        let s = &mut *wcx.settings;
        let rc = &mut self.rows;
        let mut goto = None;
        widgets::group(ui, "Assembling", true);
        let pseudo = row(
            ui,
            rc,
            F::AllowPseudo,
            "Allow pseudo-instructions and extended forms",
            "li, la, move and blt expand into real instructions. Turn this off to practise writing only real \
             MIPS instructions. Changing it reassembles the program.",
            if previewing {
                ""
            } else {
                "Pseudo-instructions like li, la, move and blt expand into real instructions. Turn this off to \
                 practise writing only real MIPS instructions. Changing it reassembles the program."
            },
            Some(s.allow_pseudo),
            |_| {},
        );
        if pseudo.hovered
            && let Some(text) = &preview
        {
            let gap = 6.0 * metrics(ui).s;
            ui.add_space(gap);
            widgets::titled_notice(ui, Role::Hi, "Before you switch pseudo-instructions off", text);
            ui.add_space(gap);
        }
        if pseudo.toggled {
            s.allow_pseudo = !s.allow_pseudo;
        }
        toggle_row(
            ui,
            rc,
            F::AutoAssemble,
            "Assemble automatically before Run / Step",
            "When the source changed since the last assemble, Run and Step assemble it first.",
            &mut s.auto_assemble,
        );
        toggle_row(
            ui,
            rc,
            F::LiveCheck,
            "Check as you type",
            "Errors show in the editor and the Problems tab while you type, without assembling.",
            &mut s.live_check,
        );
        toggle_row(
            ui,
            rc,
            F::LintHints,
            "Extra checks: unused labels, delay slots, $k0/$k1",
            "Warn about .data labels nothing uses, branches that would act differently with delay slots on, and \
             writes to the exception handler’s registers.",
            &mut s.lint_hints,
        );

        widgets::group(ui, "After assembling", false);
        toggle_row(
            ui,
            rc,
            F::ShowTextAfterAssemble,
            "Show the listing",
            "After Assemble (F3) succeeds, switch to the machine-code listing (stage 2 · Assemble here), as MARS \
             does.",
            &mut s.show_text_after_assemble,
        );
        toggle_row(
            ui,
            rc,
            F::ClearLogOnAssemble,
            "Clear old messages when assembling",
            "Start each assembly with an empty Messages tab, so old errors don’t linger.",
            &mut s.clear_log_on_assemble,
        );

        widgets::group(ui, "Set on other pages", false);
        let mut other_page = |ui: &mut Ui, field, label: &str, help: &str, link: &str, page| {
            let id_field = field;
            row(ui, rc, id_field, label, help, "", None, |ui| {
                if widgets::link_chip(ui, link).clicked() {
                    goto = Some(page);
                }
            });
        };
        other_page(
            ui,
            F::DelaySlots,
            "Branch delay slots",
            "Changes how branches and jumps assemble; changing it reassembles.",
            "Machine ›",
            SettingsPage::Machine,
        );
        other_page(
            ui,
            F::RegNames,
            "Register names in listings",
            "$t0 or $8 in the listing, the Code view, the Inspector and exported listings.",
            "Display ›",
            SettingsPage::Display,
        );
        // The links are not the rows of their settings: forget their rects.
        self.rows.rects.retain(|(f, _)| !matches!(f, F::DelaySlots | F::RegNames));
        if let Some(page) = goto {
            self.page = Some(page);
            self.focus = None;
        }
    }

    /// The pseudo-instruction use of `program`, cached per program.
    fn pseudo_use(&mut self, program: &Arc<Program>) -> PseudoUse {
        if let Some((weak, used)) = &self.pseudo
            && std::ptr::eq(weak.as_ptr(), Arc::as_ptr(program))
        {
            return used.clone();
        }
        let used = preview::pseudo_use(program);
        self.pseudo = Some((Arc::downgrade(program), used.clone()));
        used
    }

    // ------------------------------------------------------------ Editor

    fn editor_page(&mut self, ui: &mut Ui, s: &mut Settings) {
        use SettingsField as F;
        let p = palette(ui);
        let m = metrics(ui);
        let rc = &mut self.rows;
        let range = MIN_FONT_SIZE..=MAX_FONT_SIZE;
        widgets::group(ui, "Text size", true);
        row(
            ui,
            rc,
            F::FontSize,
            "Text size",
            "Size of menus, labels and buttons (8–32 pt).",
            "Size of menus, labels and buttons.",
            None,
            |ui| {
                widgets::slider_chip(ui, "font_size", &mut s.font_size, range.clone());
            },
        );
        row(
            ui,
            rc,
            F::CodeFontSize,
            "Code size",
            "The monospace font used for code, values and the console (8–32 pt).",
            "Size of the monospace font used for code, values and the console.",
            None,
            |ui| {
                widgets::slider_chip(ui, "code_font_size", &mut s.code_font_size, range.clone());
            },
        );

        widgets::group(ui, "Editing", false);
        row(
            ui,
            rc,
            F::TabWidth,
            "Tab width",
            "Number of spaces inserted when you press Tab in the editor (1–16).",
            "Number of spaces inserted when you press Tab in the editor.",
            None,
            |ui| {
                widgets::value_chip(ui, egui::DragValue::new(&mut s.tab_width).range(1..=16));
            },
        );
        toggle_row(
            ui,
            rc,
            F::ShowLineNumbers,
            "Show line numbers",
            "Numbers in the editor’s left margin, next to the breakpoint gutter.",
            &mut s.show_line_numbers,
        );
        toggle_row(
            ui,
            rc,
            F::ListingShowExpansions,
            "Show pseudo expansions in the listing",
            "Every word a pseudo-instruction expands to gets its own row in the Assemble listing; off shows the \
             first word with a +n badge.",
            &mut s.listing_show_expansions,
        );

        // PREVIEW, with its caption on the right of the title.
        ui.add_space(widgets::GROUP_GAP * m.s);
        let title_top = ui.cursor().top();
        crate::wb::window::section_title(ui, "Preview", crate::wb::Tone::Muted);
        let caption = preview::preview_caption(s.code_font_size, s.tab_width);
        let laid = text::glyph_text(ui, TypeRole::Ui, &caption, Color32::PLACEHOLDER, TextWrapping::no_max_width());
        let right = ui.max_rect().right();
        laid.paint(ui.painter(), pos2(right - laid.size().x, title_top), p.muted);
        ui.add_space(6.0 * m.s);
        preview::editor_preview(ui, s.tab_width, s.show_line_numbers);
        ui.add_space(6.0 * m.s);
        ui.scope(|ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            text::label_with_glyphs(
                ui,
                TypeRole::Ui,
                "Also on the keyboard: View ▸ Larger text / Smaller text / Reset text size change both sizes \
                 together.",
                p.muted,
            );
        });
    }

    // ------------------------------------------------------------ Display

    fn display_page(&mut self, ui: &mut Ui, s: &mut Settings) {
        use SettingsField as F;
        let p = palette(ui);
        let m = metrics(ui);
        widgets::group(ui, "Theme", true);
        ui.add_space(10.0 * m.s);
        let gap = 10.0 * m.s;
        let width = ui.available_width();
        let card_w = (width - 3.0 * gap) / 4.0;
        let (cards, _) = ui.allocate_exact_size(vec2(width, preview::theme_card_h(ui)), Sense::hover());
        self.rows.reveal(ui, F::Theme, cards);
        let chosen = s.theme_choice();
        let os = ui.ctx().os();
        for (i, (choice, name)) in preview::CARDS.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                pos2(cards.left() + i as f32 * (card_w + gap), cards.top()),
                vec2(card_w, cards.height()),
            );
            let note = preview::card_note(choice, os, choice == chosen);
            if preview::theme_card(ui, rect, choice, name, &note, choice == chosen).clicked() {
                s.set_theme_choice(choice);
            }
        }

        let rc = &mut self.rows;
        widgets::group(ui, "Values", false);
        toggle_row(
            ui,
            rc,
            F::RegNames,
            "Show names ($t0) instead of numbers ($8)",
            "Affects disassembly in the listing, the Code view, the Inspector and exports.",
            &mut s.reg_names,
        );
        let outline = if p.id != crate::theme::ThemeId::Light {
            "Registers, memory and variables that just changed get an outline."
        } else {
            "Registers, memory and variables that just changed get an orange outline."
        };
        toggle_row(
            ui,
            rc,
            F::HighlightChanges,
            "Highlight values changed by the last step or run",
            outline,
            &mut s.highlight_changes,
        );
        row(
            ui,
            rc,
            F::RegFormat,
            "Register values",
            "Hex, Decimal, Unsigned, Binary, ASCII or Float.",
            "The format the Registers tab starts with.",
            None,
            |ui| format_chip(ui, &mut s.reg_format),
        );
        row(
            ui,
            rc,
            F::MemFormat,
            "Memory values",
            "The same choices plus Double, as in the Memory tab.",
            "The format the Memory tab starts with.",
            None,
            |ui| mem_format_chip(ui, &mut s.mem_format),
        );

        widgets::group(ui, "Startup", false);
        toggle_row(
            ui,
            rc,
            F::ShowWelcome,
            "Show tips when the simulator starts",
            "The Welcome window. Help ▸ Welcome tips opens it any time.",
            &mut s.show_welcome,
        );

        ui.add_space(widgets::GROUP_GAP * m.s);
        let mut body = text::format(ui, TypeRole::Ui, p.muted);
        body.line_height = Some(18.0 / 12.0 * body.font_id.size);
        let bold =
            TextFormat { font_id: text::font_weighted(ui, TypeRole::Ui, Weight::Bold), color: p.ink, ..body.clone() };
        let runs = [
            ("The default theme is ", body.clone()),
            ("Dark", bold),
            (". The Registers and Memory tabs keep their own format menus — these set what they start with.", body),
        ];
        let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(ui.available_width()));
        let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), r.min, p.muted);
    }
}

/// A checkbox row whose label and help are its hover text too.
fn toggle_row(ui: &mut Ui, rc: &mut RowCx, field: SettingsField, label: &str, help: &str, value: &mut bool) {
    if row(ui, rc, field, label, help, "", Some(*value), |_| {}).toggled {
        *value = !*value;
    }
}

/// `"50,000"` or `"50,000 steps"` typed into a count field.
fn parse_count(text: &str) -> Option<f64> {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The register-format dropdown chip ("Hex ▾").
fn format_chip(ui: &mut Ui, value: &mut NumFormat) {
    let _ = chip::dropdown_chip(ui, "mips-settings-regs-format", value.label(), |ui| {
        for f in NumFormat::ALL {
            if menu::item(ui, menu::MenuItem::new(f.label()).check(*value == f)).clicked() {
                *value = f;
                ui.close();
            }
        }
    });
}

/// The memory-format dropdown chip: the Memory tab's choices, with Double.
fn mem_format_chip(ui: &mut Ui, value: &mut NumFormat) {
    use crate::panels::memory::{DOUBLE_LABEL, MEM_FORMATS, double_view, format_label, set_double_view};
    let ctx = ui.ctx().clone();
    let _ = chip::dropdown_chip(ui, "mips-settings-mem-format", format_label(&ctx, *value), |ui| {
        let double = double_view(&ctx, *value);
        for f in MEM_FORMATS {
            if menu::item(ui, menu::MenuItem::new(f.label()).check(!double && *value == f)).clicked() {
                *value = f;
                set_double_view(&ctx, value, false);
                ui.close();
            }
            if f == NumFormat::Float && menu::item(ui, menu::MenuItem::new(DOUBLE_LABEL).check(double)).clicked() {
                set_double_view(&ctx, value, true);
                ui.close();
            }
        }
    });
}

/// The window's size in board px: 900 × 700, lowered so that, centred on the
/// screen, it stays inside the workspace below the header (R25).
fn window_size(ctx: &egui::Context, workspace: Rect) -> egui::Vec2 {
    let s = crate::wb::metrics::metrics_ctx(ctx).s;
    let screen = ctx.content_rect();
    let mut height: f32 = 700.0;
    if workspace.is_positive() && screen.is_positive() {
        let margin = 8.0 * s;
        let cy = screen.center().y;
        let room = 2.0 * (cy - workspace.top() - margin).min(workspace.bottom() - margin - cy);
        height = height.min((room / s).max(200.0));
    }
    vec2(900.0, height)
}

/// The settings that re-assemble a loaded program when they change.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Reassembling {
    delay_slots: bool,
    start_at_main: bool,
    allow_pseudo: bool,
}

impl Reassembling {
    fn of(s: &Settings) -> Self {
        Self {
            delay_slots: s.machine.delay_slots,
            start_at_main: s.machine.start_at_main,
            allow_pseudo: s.allow_pseudo,
        }
    }

    /// The notice of a change from `self` to `after`: its page and reason.
    fn change(self, after: &Self) -> Option<(SettingsPage, String)> {
        let on_off = |on: bool| if on { "on" } else { "off" };
        if self.delay_slots != after.delay_slots {
            Some((SettingsPage::Machine, format!("Delay slots turned {}", on_off(after.delay_slots))))
        } else if self.start_at_main != after.start_at_main {
            Some((SettingsPage::Machine, format!("Start at main turned {}", on_off(after.start_at_main))))
        } else if self.allow_pseudo != after.allow_pseudo {
            Some((SettingsPage::Assembler, format!("Pseudo-instructions turned {}", on_off(after.allow_pseudo))))
        } else {
            None
        }
    }
}

/// Hover text of the program-arguments field.
const ARGS_HINT: &str = "Arguments passed to the program, as in MARS: the program starts with argc (the number \
                         of arguments) in $a0 and argv in $a1, the address of an array of pointers to the \
                         NUL-terminated argument strings, which are stored at the top of the stack. Separate \
                         arguments with spaces; put an argument with spaces in quotes, e.g. \"two words\". \
                         Backslashes are kept as typed (C:\\data\\in.txt), except \\\" for a quote inside \
                         quotes. They are passed when the program is assembled or reset (F12).";

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
