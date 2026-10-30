//! MIPS Assembly Simulator — desktop application entry point.

// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    mips_gui::run()
}
