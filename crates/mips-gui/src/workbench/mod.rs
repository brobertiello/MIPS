//! The workbench: the stage model and the dock that holds every panel (SS §5).

pub mod drawer;
pub mod layout;
pub mod viewer;

pub use viewer::Viewer;

use serde::{Deserialize, Serialize};

/// The three stages of the workbench.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stage {
    Write,
    Assemble,
    Run,
}

impl Stage {
    pub const ALL: [Stage; 3] = [Stage::Write, Stage::Assemble, Stage::Run];

    /// 1, 2 or 3.
    pub fn number(self) -> u8 {
        match self {
            Stage::Write => 1,
            Stage::Assemble => 2,
            Stage::Run => 3,
        }
    }

    /// "Write", "Assemble" or "Run".
    pub fn label(self) -> &'static str {
        match self {
            Stage::Write => "Write",
            Stage::Assemble => "Assemble",
            Stage::Run => "Run",
        }
    }
}

/// A tab group of a stage's dock (a tab's home).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockGroup {
    WriteMain,
    WriteSide,
    AssembleMain,
    AssembleSide,
    RunMain,
    RunConsole,
    RunTop,
    RunBottom,
}

/// The layout for the content width: ≥ 1360, ≥ 1100, < 1100 points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    Wide,
    Medium,
    Compact,
}

impl LayoutMode {
    /// The mode for a content width in points.
    pub fn of(content_width: f32) -> LayoutMode {
        if content_width >= 1360.0 {
            LayoutMode::Wide
        } else if content_width >= 1100.0 {
            LayoutMode::Medium
        } else {
            LayoutMode::Compact
        }
    }

    /// Page gutter (px): 20 Wide, 16 Medium and Compact.
    pub fn gutter(self) -> f32 {
        match self {
            LayoutMode::Wide => 20.0,
            LayoutMode::Medium | LayoutMode::Compact => 16.0,
        }
    }

    /// Gap between docks (px): 16 Wide, 12 Medium and Compact.
    pub fn gap(self) -> f32 {
        match self {
            LayoutMode::Wide => 16.0,
            LayoutMode::Medium | LayoutMode::Compact => 12.0,
        }
    }
}
