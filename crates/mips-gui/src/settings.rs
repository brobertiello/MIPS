//! Persisted user preferences.
//!
//! OWNED BY: GUI shell agent, who may ADD fields (with `#[serde(default)]`
//! defaults) and the settings window, but must not rename or remove the
//! fields below — other panels read them.

use crate::format::NumFormat;
use mips_core::MachineConfig;
use mips_core::layout::DATA_BASE;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePref {
    #[default]
    Dark,
    Light,
    System,
}

/// MARS-style bitmap display configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BitmapSettings {
    /// Pixels per unit, horizontally.
    pub unit_width: u32,
    /// Pixels per unit, vertically.
    pub unit_height: u32,
    /// Display width in pixels.
    pub display_width: u32,
    /// Display height in pixels.
    pub display_height: u32,
    /// Address of the top-left unit; each unit is one word `0x00RRGGBB`.
    pub base_address: u32,
}

impl Default for BitmapSettings {
    fn default() -> Self {
        Self { unit_width: 8, unit_height: 8, display_width: 256, display_height: 256, base_address: DATA_BASE }
    }
}

/// Pipeline visualiser options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PipelineSettings {
    /// Forwarding (bypassing) paths enabled.
    pub forwarding: bool,
    /// Branches resolve in ID (true, 1-cycle penalty) or EX (false, 2 cycles).
    pub branch_in_id: bool,
    /// Number of most recent instructions shown in the diagram.
    pub rows: usize,
}

impl Default for PipelineSettings {
    fn default() -> Self {
        Self { forwarding: true, branch_in_id: true, rows: 16 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemePref,
    /// UI scale in points for body text.
    pub font_size: f32,
    /// Monospace size used by the editor, console and tables.
    pub code_font_size: f32,
    pub machine: MachineConfig,
    pub allow_pseudo: bool,
    /// Assemble automatically when Run/Step is pressed on modified source.
    pub auto_assemble: bool,
    /// Show `$t0` (true) or `$8` (false) in disassembly.
    pub reg_names: bool,
    /// Register value display format.
    pub reg_format: NumFormat,
    /// Memory value display format.
    pub mem_format: NumFormat,
    /// Run speed in instructions per second; 0 = as fast as possible.
    pub run_speed: u32,
    pub bitmap: BitmapSettings,
    pub pipeline: PipelineSettings,
    /// Most recent first.
    pub recent_files: Vec<PathBuf>,
    pub clear_console_on_reset: bool,
    pub tab_width: usize,
    pub show_line_numbers: bool,
    /// Highlight values that changed during the last step/run.
    pub highlight_changes: bool,
    /// Show the welcome tips on startup.
    pub show_welcome: bool,
    /// Switch to the Text Segment tab after an explicit Assemble (F3) succeeds.
    pub show_text_after_assemble: bool,
    /// Clear the Messages panel at the start of every assembly.
    pub clear_log_on_assemble: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePref::Dark,
            font_size: 14.0,
            code_font_size: 14.0,
            machine: MachineConfig::default(),
            allow_pseudo: true,
            auto_assemble: true,
            reg_names: true,
            reg_format: NumFormat::Hex,
            mem_format: NumFormat::Hex,
            run_speed: 0,
            bitmap: BitmapSettings::default(),
            pipeline: PipelineSettings::default(),
            recent_files: Vec::new(),
            clear_console_on_reset: true,
            tab_width: 4,
            show_line_numbers: true,
            highlight_changes: true,
            show_welcome: true,
            show_text_after_assemble: true,
            clear_log_on_assemble: true,
        }
    }
}

impl Settings {
    /// Remember a file as most recently used (keeps 10).
    pub fn add_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(10);
    }
}
