//! MIPS Assembly Simulator — desktop application entry point.

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod appearance;
mod args;
mod breakpoint_list;
mod commands;
mod dialogs;
mod docking;
mod document;
mod examples;
mod export;
mod files;
mod format;
mod icon;
mod include_viewer;
mod menus;
mod panels;
mod persist;
mod range_dialog;
mod reports;
mod run_loop;
mod settings;
mod settings_ui;
mod shortcuts;
mod statistics;
mod status_bar;
mod theme;
mod toolbar;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("MIPS Assembly Simulator")
            .with_app_id("mips-assembly-simulator")
            .with_icon(icon::app_icon())
            .with_drag_and_drop(true)
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "MIPS Assembly Simulator",
        options,
        Box::new(|cc| Ok(Box::new(app::MipsApp::new(cc)))),
    )
}
