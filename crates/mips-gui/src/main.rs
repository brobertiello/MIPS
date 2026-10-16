//! MIPS Assembly Simulator — desktop application entry point.

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod document;
mod examples;
mod format;
mod panels;
mod settings;
mod theme;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MIPS Assembly Simulator")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MIPS Assembly Simulator",
        options,
        Box::new(|cc| Ok(Box::new(app::MipsApp::new(cc)))),
    )
}
