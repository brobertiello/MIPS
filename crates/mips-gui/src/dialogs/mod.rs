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

/// Width of dialog text before it wraps.
pub const DIALOG_WIDTH: f32 = 420.0;
