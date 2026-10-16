//! The Settings window. It edits [`Settings`] in place; the app shell
//! notices what changed at the end of the frame and applies it.

use crate::appearance::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::format::NumFormat;
use crate::run_loop::{SPEED_PRESETS, speed_label};
use crate::settings::{Settings, ThemePref};
use eframe::egui::{self, Id, RichText};

/// Theme choices with labels.
pub const THEMES: [(ThemePref, &str); 3] =
    [(ThemePref::Dark, "Dark"), (ThemePref::Light, "Light"), (ThemePref::System, "Follow system")];

/// Largest step-back history the settings allow (about 0.8 GB when full).
pub const MAX_HISTORY_LIMIT: usize = 1_000_000;

/// Measured memory use of the undo history per remembered step, in bytes:
/// each step record is 624 bytes, and the history's ring buffer grows to a
/// power-of-two capacity, which comes to about 0.82 KB per step when full.
const HISTORY_BYTES_PER_STEP: f64 = 820.0;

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
         remembered takes about 0.82 KB, so {} steps use {} once the history is full (at most {} steps).",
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

/// Draw the settings window (when `open`).
pub fn settings_window(ctx: &egui::Context, open: &mut bool, settings: &mut Settings) {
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
                contents(ui, settings);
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

fn contents(ui: &mut egui::Ui, s: &mut Settings) {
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
                ui.radio_value(&mut s.theme, theme, label);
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
        format_combo(ui, "mem", &mut s.mem_format);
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
        // The default 50,000 steps measure about 39-41 MB (0.82 KB per step).
        assert_eq!(history_memory_text(50_000), "about 41 MB");
        assert_eq!(history_memory_text(MAX_HISTORY_LIMIT), "about 820 MB");
        assert_eq!(history_memory_text(5_000), "about 4.1 MB");
        assert_eq!(history_memory_text(100), "about 82 KB");
        assert_eq!(history_memory_text(0), "no memory");
        let hint = history_hint(50_000);
        assert!(hint.contains("50,000 steps use about 41 MB") && hint.contains("1,000,000"), "{hint}");
        assert!(MAX_HISTORY_LIMIT <= 1_000_000, "a larger history could exhaust a student's RAM");
    }

    #[test]
    fn theme_list_covers_all() {
        let themes: Vec<ThemePref> = THEMES.iter().map(|t| t.0).collect();
        assert!(themes.contains(&ThemePref::Dark));
        assert!(themes.contains(&ThemePref::Light));
        assert!(themes.contains(&ThemePref::System));
    }
}
