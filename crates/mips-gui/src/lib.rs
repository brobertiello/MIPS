//! MIPS Assembly Simulator — the desktop application as a library.
//!
//! The binary `mips-sim` (`main.rs`) only calls [`run`]. Every module is
//! public, so items that one module publishes for another never need an edit
//! in this file.

pub mod app;
pub mod appearance;
pub mod args;
pub mod assemble_stage;
pub mod breakpoint_list;
pub mod build_report;
pub mod clock;
pub mod commands;
pub mod dialogs;
#[cfg(test)]
pub mod docking;
#[cfg(test)]
mod docs_shots;
pub mod document;
pub mod examples;
pub mod export;
pub mod export_sheet;
pub mod files;
pub mod fonts;
pub mod format;
pub mod header;
pub mod history_bar;
pub mod icon;
pub mod include_viewer;
pub mod lints;
pub mod live_check;
pub mod menus;
pub mod notify;
pub mod panels;
pub mod persist;
pub mod quickfix;
pub mod range_dialog;
pub mod reference_window;
pub mod reports;
pub mod run_controls;
pub mod run_loop;
pub mod run_state;
pub mod settings;
pub mod settings_ui;
pub mod shortcuts;
#[cfg(test)]
pub mod shots;
pub mod statistics;
pub mod status_bar;
pub mod text_diff;
pub mod theme;
#[cfg(test)]
pub mod theme_audit;
pub mod toasts;
pub mod toolbar;
pub mod wb;
pub mod workbench;
pub mod write_stage;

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
        // First start only: the OS's default spot can put the bottom of a
        // 900 px window under the taskbar. Later starts restore the saved spot.
        centered: true,
        ..Default::default()
    };
    eframe::run_native("MIPS Assembly Simulator", options, Box::new(|cc| Ok(Box::new(app::MipsApp::new(cc)))))
}
