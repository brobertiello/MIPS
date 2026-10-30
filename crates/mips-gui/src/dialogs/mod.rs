//! Modal dialogs and informational windows: syscall dialogs (50–59), the
//! unsaved-changes prompt, Welcome, About and Keyboard shortcuts.

pub mod help;
pub mod syscall;
pub mod unsaved;
pub mod welcome;

pub use help::*;
pub use syscall::*;
pub use unsaved::*;
pub use welcome::*;

use crate::breakpoint_list::BreakpointBook;
use crate::commands::{Command, UiState};
use crate::document::Document;
use crate::header::HeaderAnchors;
use crate::notify::Notifier;
use crate::panels::{Action, MessageLog};
use crate::run_state::RunView;
use crate::settings::Settings;
use crate::settings_ui::LoadedState;
use crate::workbench::Stage;
use eframe::egui::Rect;
use mips_core::Machine;

/// Width of dialog text before it wraps.
pub const DIALOG_WIDTH: f32 = 420.0;

/// Everything a window may read or change while drawing (WN §17). Each window
/// keeps its own open state and exposes `show(&mut self, ctx, &mut WindowCtx)`
/// returning its own event type, which `app/windows.rs` handles.
pub struct WindowCtx<'a> {
    pub machine: &'a mut Machine,
    pub doc: &'a mut Document,
    pub settings: &'a mut Settings,
    pub log: &'a mut MessageLog,
    pub ui: &'a UiState,
    pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook,
    pub notifier: &'a mut Notifier,
    pub stage: Stage,
    /// The workspace between the header and the bottom chrome.
    pub workspace: Rect,
    /// `egui` time.
    pub now: f64,
    pub loaded: &'a LoadedState<'a>,
    pub actions: &'a mut Vec<Action>,
    pub commands: &'a mut Vec<Command>,
    /// The document's display name: the example name or the file name.
    pub file_label: &'a str,
    /// Some(example name) while the document is an unsaved example copy.
    pub example: Option<&'a str>,
    /// Header button rects; the Breakpoints window anchors under its button.
    pub anchors: HeaderAnchors,
}
