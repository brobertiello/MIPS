//! Persisted user preferences.
//!
//! New fields are added with `#[serde(default)]` defaults so older settings
//! files still load. Existing fields are not renamed or removed: other panels
//! read them, and renaming would drop the stored value.

use crate::format::NumFormat;
use mips_core::MachineConfig;
use mips_core::layout::DATA_BASE;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The stored theme. It keeps its three serialized variants (PLAN D60), so an
/// older build still reads the file; Phosphor is stored as `theme: Dark` plus
/// [`Settings::phosphor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemePref {
    #[default]
    Dark,
    Light,
    System,
}

/// The theme the user picks (menus, the Settings cards, appearance): the
/// three stored preferences plus Phosphor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeChoice {
    Light,
    Dark,
    System,
    Phosphor,
}

/// A page of the Settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsPage {
    Machine,
    ProgramArguments,
    Assembler,
    Editor,
    Display,
}

/// One option of the Settings window that a banner or link can point at
/// (`Action::OpenSettingsAt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsFocus {
    DelaySlots,
    StartAtMain,
    SelfModifyingCode,
    RandomSeed,
    StepBackHistory,
    PipelineTrace,
    FileIo,
    EchoInput,
    ProgramArguments,
    AllowPseudo,
    AutoAssemble,
    ShowTextAfterAssemble,
    ClearLogOnAssemble,
    LiveCheck,
    LintHints,
    TextSize,
    CodeSize,
    TabWidth,
    LineNumbers,
    Theme,
    RegNames,
    HighlightChanges,
    RegisterFormat,
    MemoryFormat,
    ShowWelcome,
    KeyQueueCap,
}

impl SettingsFocus {
    /// The page the option is on.
    pub fn page(self) -> SettingsPage {
        use SettingsFocus as F;
        match self {
            F::DelaySlots
            | F::StartAtMain
            | F::SelfModifyingCode
            | F::RandomSeed
            | F::StepBackHistory
            | F::PipelineTrace
            | F::FileIo
            | F::EchoInput
            | F::KeyQueueCap => SettingsPage::Machine,
            F::ProgramArguments => SettingsPage::ProgramArguments,
            F::AllowPseudo
            | F::AutoAssemble
            | F::ShowTextAfterAssemble
            | F::ClearLogOnAssemble
            | F::LiveCheck
            | F::LintHints => SettingsPage::Assembler,
            F::TextSize | F::CodeSize | F::TabWidth | F::LineNumbers => SettingsPage::Editor,
            F::Theme | F::RegNames | F::HighlightChanges | F::RegisterFormat | F::MemoryFormat | F::ShowWelcome => {
                SettingsPage::Display
            }
        }
    }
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
    /// The Phosphor theme (stored next to `theme: Dark`, PLAN D60).
    #[serde(default)]
    pub phosphor: bool,
    /// Check the source for errors while typing.
    pub live_check: bool,
    /// Show the lint hints (unused labels, delay slots, kernel registers).
    pub lint_hints: bool,
    /// Show the expansions of pseudo-instructions in the Listing.
    pub listing_show_expansions: bool,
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
            phosphor: false,
            live_check: true,
            lint_hints: true,
            listing_show_expansions: true,
        }
    }
}

impl Settings {
    /// The theme as the user picked it.
    pub fn theme_choice(&self) -> ThemeChoice {
        match self.theme {
            ThemePref::Dark if self.phosphor => ThemeChoice::Phosphor,
            ThemePref::Dark => ThemeChoice::Dark,
            ThemePref::Light => ThemeChoice::Light,
            ThemePref::System => ThemeChoice::System,
        }
    }

    /// Store a theme choice (Phosphor as `theme: Dark` + `phosphor: true`).
    pub fn set_theme_choice(&mut self, c: ThemeChoice) {
        (self.theme, self.phosphor) = match c {
            ThemeChoice::Light => (ThemePref::Light, false),
            ThemeChoice::Dark => (ThemePref::Dark, false),
            ThemeChoice::System => (ThemePref::System, false),
            ThemeChoice::Phosphor => (ThemePref::Dark, true),
        };
    }

    /// Remember a file as most recently used (keeps 10).
    pub fn add_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_choices_round_trip_through_the_stored_fields() {
        let mut s = Settings::default();
        for c in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System, ThemeChoice::Phosphor] {
            s.set_theme_choice(c);
            assert_eq!(s.theme_choice(), c);
        }
        s.set_theme_choice(ThemeChoice::Phosphor);
        assert_eq!((s.theme, s.phosphor), (ThemePref::Dark, true), "an older build reads Dark");
    }

    #[test]
    fn settings_focus_pages() {
        assert_eq!(SettingsFocus::StepBackHistory.page(), SettingsPage::Machine);
        assert_eq!(SettingsFocus::ProgramArguments.page(), SettingsPage::ProgramArguments);
        assert_eq!(SettingsFocus::LiveCheck.page(), SettingsPage::Assembler);
        assert_eq!(SettingsFocus::TabWidth.page(), SettingsPage::Editor);
        assert_eq!(SettingsFocus::Theme.page(), SettingsPage::Display);
    }
}
