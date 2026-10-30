//! MIPS Assembly Simulator — the desktop application as a library.
//!
//! The binary `mips-sim` (`main.rs`) only calls [`run`]. Every module is
//! public, so items that one module publishes for another never need an edit
//! in this file.

pub mod app;
pub mod appearance;
pub mod args;
pub mod breakpoint_list;
pub mod commands;
pub mod dialogs;
pub mod docking;
pub mod document;
pub mod examples;
pub mod export;
pub mod files;
pub mod format;
pub mod icon;
pub mod include_viewer;
pub mod menus;
pub mod panels;
pub mod persist;
pub mod range_dialog;
pub mod reports;
pub mod run_loop;
pub mod settings;
pub mod settings_ui;
pub mod shortcuts;
pub mod statistics;
pub mod status_bar;
pub mod theme;
#[cfg(test)]
pub mod theme_audit;
pub mod toolbar;
pub mod workbench;

/// Open the main window and run the application until it is closed.
pub fn run() -> eframe::Result {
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
    eframe::run_native("MIPS Assembly Simulator", options, Box::new(|cc| Ok(Box::new(app::MipsApp::new(cc)))))
}
