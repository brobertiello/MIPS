//! Help ▸ About and Help ▸ Keyboard shortcuts.

use crate::shortcuts;
use crate::theme::palette;
use eframe::egui::{self, Id, RichText};

/// Help ▸ About.
pub fn about_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("About")
        .id(Id::new("mips-about"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(400.0)
        .show(ctx, |ui| {
            ui.heading("MIPS Assembly Simulator");
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(6.0);
            ui.label(
                "A teaching tool for MIPS32 assembly language: an editor, assembler and simulator with \
                 step-by-step execution, step back, breakpoints, register and memory views, a pipeline \
                 visualiser, memory-mapped devices and a built-in reference.",
            );
            ui.add_space(6.0);
            ui.label(
                "Syntax, memory layout and system calls follow MARS, so programs and course material \
                 written for MARS work here too.",
            );
            ui.add_space(6.0);
            ui.label(RichText::new("Written in Rust with egui.").weak());
        });
}

/// Help ▸ Keyboard shortcuts.
pub fn shortcuts_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keyboard shortcuts")
        .id(Id::new("mips-shortcuts"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .show(ctx, |ui| {
            let p = palette(ui);
            for section in &shortcuts::HELP {
                ui.label(RichText::new(section.title).strong());
                egui::Grid::new(("mips-shortcuts-grid", section.title))
                    .num_columns(2)
                    .min_col_width(110.0)
                    .spacing([16.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for (sc, what) in section.rows {
                            ui.label(RichText::new(shortcuts::text(ctx, sc)).monospace().color(p.info));
                            ui.label(*what);
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
            }
            ui.label(
                RichText::new("Tip: hover over buttons and values anywhere in the simulator for an explanation.")
                    .weak(),
            );
        });
}
