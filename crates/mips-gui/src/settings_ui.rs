//! The Settings window. It edits [`Settings`] in place; the app shell
//! notices what changed at the end of the frame and applies it.

use crate::appearance::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::dialogs::WindowCtx;
use crate::format::NumFormat;
use crate::run_loop::{SPEED_PRESETS, speed_label};
use crate::settings::{Settings, SettingsFocus, SettingsPage, ThemeChoice};
use eframe::egui::{self, Id, RichText};

/// Theme choices with labels.
pub const THEMES: [(ThemeChoice, &str); 4] = [
    (ThemeChoice::Dark, "Dark"),
    (ThemeChoice::Light, "Light"),
    (ThemeChoice::System, "Follow system"),
    (ThemeChoice::Phosphor, "Phosphor"),
];

/// Largest step-back history the settings allow (about 0.7 GB when full).
pub const MAX_HISTORY_LIMIT: usize = 1_000_000;

/// Measured memory use of the undo history per remembered step, in bytes:
/// `StepRecord` is 656 bytes; with the per-step memory journals a full
/// history measures 0.65-0.72 KB per step (the history grows by doubling but
/// never past its limit, so there is no power-of-two rounding).
const HISTORY_BYTES_PER_STEP: f64 = 700.0;

/// `"about 39 MB"`: the estimated memory of a full history of `limit` steps.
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
         remembered takes about 0.7 KB, so {} steps use {} once the history is full (at most {} steps).",
        crate::run_loop::group_thousands(limit as u64),
        history_memory_text(limit),
        crate::run_loop::group_thousands(MAX_HISTORY_LIMIT as u64)
    )
}

/// Reset everything except the recent-files list (and the welcome toggle).
pub fn restore_defaults(settings: &mut Settings) {
    let recent = std::mem::take(&mut settings.recent_files);
    let welcome = settings.show_welcome;
    *settings = Settings::default();
    settings.recent_files = recent;
    settings.show_welcome = welcome;
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title).strong().size(ui.style().text_styles[&egui::TextStyle::Body].size * 1.1));
    ui.separator();
}

fn grid(ui: &mut egui::Ui, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    // A fixed first-column width keeps the controls of every section aligned.
    egui::Grid::new(("mips-settings", id)).num_columns(2).spacing([24.0, 6.0]).min_col_width(140.0).show(ui, add);
}

fn format_combo(ui: &mut egui::Ui, id: &str, value: &mut NumFormat) {
    egui::ComboBox::from_id_salt(("mips-settings-format", id)).selected_text(value.label()).show_ui(ui, |ui| {
        for f in NumFormat::ALL {
            ui.selectable_value(value, f, f.label());
        }
    });
}

/// The memory format selector: the same choices as the Memory panel's,
/// including Double.
fn mem_format_combo(ui: &mut egui::Ui, value: &mut NumFormat) {
    use crate::panels::memory::{format_choices, format_label};
    egui::ComboBox::from_id_salt(("mips-settings-format", "mem"))
        .selected_text(format_label(ui.ctx(), *value))
        .show_ui(ui, |ui| format_choices(ui, value));
}

/// What the settings window remembers between frames.
#[derive(Clone, Debug, Default)]
pub struct SettingsUi {
    /// The window is shown.
    pub open: bool,
    /// The page to show (SETTINGS lays the window out in pages).
    pub page: Option<SettingsPage>,
    /// The option to scroll to and highlight.
    pub focus: Option<SettingsFocus>,
    /// The program-arguments line as typed (with the user's own quoting).
    args_text: String,
    /// The arguments `args_text` was last split into (or built from).
    args_shown: Vec<String>,
}

impl SettingsUi {
    /// Open the window, optionally on a page and at an option.
    pub fn open(&mut self, page: Option<SettingsPage>, focus: Option<SettingsFocus>) {
        self.open = true;
        self.page = page.or(focus.map(SettingsFocus::page));
        self.focus = focus;
    }

    /// Draw the window while open. Stub → SETTINGS: today's single-page window.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) {
        // stub → SETTINGS
        if !self.open {
            return;
        }
        let mut open = true;
        settings_window(ctx, &mut open, wcx.settings, self, wcx.loaded);
        self.open = open;
    }

    /// Keep the typed line when it still describes `args`; otherwise (the
    /// arguments were changed elsewhere, e.g. by Restore defaults) show `args`.
    fn sync_args(&mut self, args: &[String]) {
        if self.args_shown != args {
            self.args_text = crate::args::join_args(args);
            self.args_shown = args.to_vec();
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

/// Draw the settings window (when `open`).
pub fn settings_window(
    ctx: &egui::Context,
    open: &mut bool,
    settings: &mut Settings,
    state: &mut SettingsUi,
    loaded: &LoadedState,
) {
    let mut close = false;
    egui::Window::new("Settings")
        .id(Id::new("mips-settings-window"))
        .open(open)
        .collapsible(false)
        .resizable(true)
        .default_width(520.0)
        .default_height(560.0)
        .show(ctx, |ui| {
            // Leave room for the button row below the scrolling contents.
            let footer = ui.spacing().interact_size.y + 3.0 * ui.spacing().item_spacing.y + 4.0;
            let max_height = (ui.available_height() - footer).max(120.0);
            egui::ScrollArea::vertical().max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
                contents(ui, settings, state, loaded);
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Restore defaults")
                    .on_hover_text("Reset every setting to its default value (your recent files are kept).")
                    .clicked()
                {
                    restore_defaults(settings);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        });
    if close {
        *open = false;
    }
}

/// Hover text of the program-arguments field.
const ARGS_HINT: &str = "Arguments passed to the program, as in MARS: the program starts with argc (the number \
                         of arguments) in $a0 and argv in $a1, the address of an array of pointers to the \
                         NUL-terminated argument strings, which are stored at the top of the stack. Separate \
                         arguments with spaces; put an argument with spaces in quotes, e.g. \"two words\". \
                         Backslashes are kept as typed (C:\\data\\in.txt), except \\\" for a quote inside \
                         quotes. They are passed when the program is assembled or reset (F12).";

/// The "Program arguments" row: a one-line field split like a shell command line.
fn program_args_row(ui: &mut egui::Ui, s: &mut Settings, state: &mut SettingsUi, loaded: &LoadedState) {
    ui.label("Program arguments").on_hover_text(ARGS_HINT);
    ui.vertical(|ui| {
        state.sync_args(&s.machine.program_args);
        let field = egui::TextEdit::singleline(&mut state.args_text)
            .hint_text("e.g. data.txt 10 \"two words\"")
            .desired_width(280.0)
            .font(egui::TextStyle::Monospace);
        let changed = ui.add(field).on_hover_text(ARGS_HINT).changed();
        let split = crate::args::split_args(&state.args_text);
        if changed && let Ok(args) = &split {
            s.machine.program_args = args.clone();
            state.args_shown = args.clone();
        }
        let p = crate::theme::palette(ui);
        ui.label(RichText::new(crate::args::describe_args(&s.machine.program_args)).weak().monospace());
        if let Err(e) = split {
            ui.label(RichText::new(e).color(p.warning));
        }
        if let Some(started) = loaded.program_args
            && started != s.machine.program_args.as_slice()
        {
            ui.label(
                RichText::new("The loaded program started with other arguments: press Reset (F12) to use these.")
                    .color(p.info),
            );
        }
    });
    ui.end_row();
}

fn contents(ui: &mut egui::Ui, s: &mut Settings, state: &mut SettingsUi, loaded: &LoadedState) {
    section(ui, "Execution");
    grid(ui, "machine", |ui| {
        ui.label("Branch delay slots");
        ui.checkbox(&mut s.machine.delay_slots, "Simulate delay slots").on_hover_text(
            "Real MIPS hardware always executes the instruction after a branch or jump (the 'delay slot'). \
             Off by default, as in MARS. Changing it reassembles the program.",
        );
        ui.end_row();

        ui.label("Start at main");
        ui.checkbox(&mut s.machine.start_at_main, "Begin execution at the 'main' label").on_hover_text(
            "When on, execution starts at the label 'main' if the program defines it; otherwise at the first \
             instruction of .text.",
        );
        ui.end_row();

        program_args_row(ui, s, state, loaded);

        ui.label("Self-modifying code");
        ui.checkbox(&mut s.machine.self_modifying_code, "Allow stores into the text segment")
            .on_hover_text("Let the program overwrite its own instructions (normally an address error).");
        ui.end_row();

        ui.label("File I/O syscalls");
        ui.checkbox(&mut s.machine.file_io, "Allow syscalls 13-16 to use real files")
            .on_hover_text("When off, open (13) always fails with -1. Relative paths are relative to the folder of the saved source file; for a program that was never saved (e.g. one opened from File > Examples) they are relative to the simulator's working directory.");
        ui.end_row();

        ui.label("Echo console input");
        ui.checkbox(&mut s.machine.echo_input, "Show typed input in the console output")
            .on_hover_text("Copies what the program reads into the console, so the transcript shows your input.");
        ui.end_row();

        ui.label("Step-back history");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut s.machine.history_limit).range(0..=MAX_HISTORY_LIMIT).speed(1000.0))
                .on_hover_text(history_hint(s.machine.history_limit));
            ui.label(RichText::new("steps").weak());
        });
        ui.end_row();

        ui.label("Pipeline trace");
        ui.horizontal(|ui| {
            ui.add(egui::DragValue::new(&mut s.machine.trace_capacity).range(0..=100_000).speed(10.0))
                .on_hover_text("How many recently executed instructions are kept for the Pipeline view.");
            ui.label(RichText::new("instructions").weak());
        });
        ui.end_row();

        ui.label("Random numbers");
        ui.horizontal(|ui| {
            let mut fixed = s.machine.random_seed.is_some();
            if ui
                .checkbox(&mut fixed, "Fixed seed")
                .on_hover_text(
                    "With a fixed seed the random syscalls (40-44) produce the same sequence every run, which \
                     makes debugging repeatable. Otherwise they are seeded from the clock.",
                )
                .changed()
            {
                s.machine.random_seed = fixed.then_some(s.machine.random_seed.unwrap_or(1));
            }
            if let Some(seed) = &mut s.machine.random_seed {
                ui.add(egui::DragValue::new(seed).range(0..=4_000_000_000u64));
            }
        });
        ui.end_row();

        ui.label("Run speed");
        egui::ComboBox::from_id_salt("mips-settings-speed")
            .height(400.0)
            .selected_text(speed_label(s.run_speed))
            .show_ui(ui, |ui| {
                for speed in SPEED_PRESETS {
                    ui.selectable_value(&mut s.run_speed, speed, speed_label(speed));
                }
            });
        ui.end_row();

        ui.label("On reset");
        ui.checkbox(&mut s.clear_console_on_reset, "Clear the console")
            .on_hover_text("When off, console output from earlier runs is kept when you press Reset (F12).");
        ui.end_row();
    });

    section(ui, "Assembler");
    grid(ui, "assembler", |ui| {
        ui.label("Pseudo-instructions");
        ui.checkbox(&mut s.allow_pseudo, "Allow pseudo-instructions and extended forms").on_hover_text(
            "Pseudo-instructions like li, la, move and blt expand into real instructions. Turn this off to \
             practise writing only real MIPS instructions. Changing it reassembles the program.",
        );
        ui.end_row();

        ui.label("Auto-assemble");
        ui.checkbox(&mut s.auto_assemble, "Assemble automatically before Run / Step")
            .on_hover_text("When the source changed since the last assemble, Run and Step assemble it first.");
        ui.end_row();

        ui.label("After assembling");
        ui.checkbox(&mut s.show_text_after_assemble, "Show the Text Segment")
            .on_hover_text("After Assemble (F3) succeeds, switch to the Text Segment tab (as MARS does).");
        ui.end_row();

        ui.label("Messages");
        ui.checkbox(&mut s.clear_log_on_assemble, "Clear old messages when assembling")
            .on_hover_text("Start each assembly with an empty Messages panel, so old errors don't linger.");
        ui.end_row();
    });

    section(ui, "Editor");
    grid(ui, "editor", |ui| {
        ui.label("Text size");
        ui.add(egui::Slider::new(&mut s.font_size, MIN_FONT_SIZE..=MAX_FONT_SIZE).step_by(1.0).suffix(" pt"))
            .on_hover_text("Size of menus, labels and buttons.");
        ui.end_row();

        ui.label("Code size");
        ui.add(egui::Slider::new(&mut s.code_font_size, MIN_FONT_SIZE..=MAX_FONT_SIZE).step_by(1.0).suffix(" pt"))
            .on_hover_text("Size of the monospace font used for code, values and the console.");
        ui.end_row();

        ui.label("Tab width");
        ui.add(egui::DragValue::new(&mut s.tab_width).range(1..=16))
            .on_hover_text("Number of spaces inserted when you press Tab in the editor.");
        ui.end_row();

        ui.label("Line numbers");
        ui.checkbox(&mut s.show_line_numbers, "Show line numbers");
        ui.end_row();
    });

    section(ui, "Display");
    grid(ui, "display", |ui| {
        ui.label("Theme");
        ui.horizontal(|ui| {
            for (theme, label) in THEMES {
                if ui.radio(s.theme_choice() == theme, label).clicked() {
                    s.set_theme_choice(theme);
                }
            }
        });
        ui.end_row();

        ui.label("Register names");
        ui.checkbox(&mut s.reg_names, "Show names ($t0) instead of numbers ($8)")
            .on_hover_text("Affects disassembly in the Text Segment, Inspector and listings.");
        ui.end_row();

        ui.label("Change highlighting");
        ui.checkbox(&mut s.highlight_changes, "Highlight values changed by the last step or run");
        ui.end_row();

        ui.label("Register values");
        format_combo(ui, "regs", &mut s.reg_format);
        ui.end_row();

        ui.label("Memory values");
        mem_format_combo(ui, &mut s.mem_format);
        ui.end_row();

        ui.label("Welcome window");
        ui.checkbox(&mut s.show_welcome, "Show tips when the simulator starts");
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn restore_keeps_recent_files() {
        let mut s = Settings::default();
        s.add_recent(PathBuf::from("a.asm"));
        s.font_size = 20.0;
        s.machine.delay_slots = true;
        s.show_welcome = false;
        restore_defaults(&mut s);
        assert_eq!(s.recent_files, vec![PathBuf::from("a.asm")]);
        assert_eq!(s.font_size, Settings::default().font_size);
        assert!(!s.machine.delay_slots);
        assert!(!s.show_welcome);
    }

    #[test]
    fn history_limit_shows_its_memory_cost() {
        // The default 50,000 steps measure about 33-36 MB (0.65-0.72 KB per step).
        assert_eq!(history_memory_text(50_000), "about 35 MB");
        assert_eq!(history_memory_text(MAX_HISTORY_LIMIT), "about 700 MB");
        assert_eq!(history_memory_text(5_000), "about 3.5 MB");
        assert_eq!(history_memory_text(100), "about 70 KB");
        assert_eq!(history_memory_text(0), "no memory");
        let hint = history_hint(50_000);
        assert!(hint.contains("about 0.7 KB"), "{hint}");
        assert!(hint.contains("50,000 steps use about 35 MB") && hint.contains("1,000,000"), "{hint}");
        const { assert!(MAX_HISTORY_LIMIT <= 1_000_000, "a larger history could exhaust a student's RAM") };
    }

    #[test]
    fn the_args_field_keeps_the_users_quoting_until_changed_elsewhere() {
        let mut state = SettingsUi::default();
        let args: Vec<String> = vec!["a b".into(), "c".into()];
        state.sync_args(&args);
        assert_eq!(state.args_text, "\"a b\" c");
        // Typed with other quoting: kept while it means the same arguments.
        state.args_text = "'a b' c".into();
        state.args_shown = crate::args::split_args(&state.args_text).unwrap();
        state.sync_args(&args);
        assert_eq!(state.args_text, "'a b' c");
        // Restore defaults cleared them: the field follows.
        state.sync_args(&[]);
        assert_eq!(state.args_text, "");
    }

    /// The window draws (headless) with arguments and a stale loaded program.
    #[test]
    fn the_window_renders_the_program_arguments() {
        let ctx = egui::Context::default();
        let mut settings = Settings::default();
        settings.machine.program_args = vec!["x".into(), "two words".into()];
        let mut state = SettingsUi::default();
        let started: Vec<String> = Vec::new();
        for _ in 0..2 {
            let mut open = true;
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
                let loaded = LoadedState { program_args: Some(&started), last_reassemble_reason: None };
                settings_window(&ctx, &mut open, &mut settings, &mut state, &loaded);
            });
            out.textures_delta.clear();
        }
        assert_eq!(state.args_text, "x \"two words\"");
        assert_eq!(settings.machine.program_args, vec!["x".to_string(), "two words".to_string()]);
    }

    #[test]
    fn theme_list_covers_all() {
        let themes: Vec<ThemeChoice> = THEMES.iter().map(|t| t.0).collect();
        assert!(themes.contains(&ThemeChoice::Dark));
        assert!(themes.contains(&ThemeChoice::Light));
        assert!(themes.contains(&ThemeChoice::System));
        assert!(themes.contains(&ThemeChoice::Phosphor));
    }
}
