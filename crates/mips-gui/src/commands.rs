//! Commands issued by the menu bar, toolbar, keyboard shortcuts and
//! windows, plus the snapshot of machine state that decides which commands
//! are currently available.

use crate::export::ExportKind;
use crate::panels::editor::EditorRequest;
use crate::panels::{Action, RefTarget, Tab};
use crate::settings::{SettingsPage, ThemeChoice};
use crate::shortcuts;
use crate::status_bar::StatusKind;
use crate::workbench::{DockGroup, Stage};
use eframe::egui::KeyboardShortcut;

/// Something the user asked the shell to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// A panel-level action (files, execution, navigation).
    Act(Action),
    /// File › Exit.
    Exit,
    /// File › Export.
    Export(ExportKind),
    /// View › Reset layout.
    ResetLayout,
    /// View › panel checkbox: close an open tab or re-open a closed one.
    ToggleTab(Tab),
    /// Open one of the shell's windows.
    OpenWindow(ShellWindow),
    /// Edit menu commands, forwarded to the editor.
    Editor(EditorCommand),
    /// F9: toggle a breakpoint on the editor's cursor line, the selected Text
    /// Segment row or the current instruction.
    ToggleBreakpointHere,
    /// Run › Run to cursor.
    RunToCursor,
    /// View › Theme.
    SetTheme(ThemeChoice),
    /// View › text size.
    FontSize(FontChange),
    /// File › Open Recent › Clear.
    ClearRecent,
    /// Toolbar / Run › Speed.
    SetSpeed(u32),
    /// Flip one of the quick settings.
    Toggle(SettingToggle),
    /// View ▸ Console / Machine dock / Registers dock: hide or show a dock group.
    ToggleGroup(DockGroup),
}

/// The shell's non-dock windows.
#[derive(Clone, Debug, PartialEq)]
pub enum ShellWindow {
    /// Settings, optionally on a page.
    Settings(Option<SettingsPage>),
    About,
    Shortcuts,
    Welcome,
    Breakpoints,
    Statistics,
    /// The Reference window, optionally at a target.
    Reference(Option<RefTarget>),
}

/// Editing commands handled by the editor panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Find,
    Replace,
    GotoLine,
    ToggleComment,
}

impl EditorCommand {
    pub const ALL: [EditorCommand; 9] = [
        EditorCommand::Undo,
        EditorCommand::Redo,
        EditorCommand::Cut,
        EditorCommand::Copy,
        EditorCommand::Paste,
        EditorCommand::Find,
        EditorCommand::Replace,
        EditorCommand::GotoLine,
        EditorCommand::ToggleComment,
    ];

    /// The editor's keyboard shortcut for this command.
    pub fn shortcut(self) -> KeyboardShortcut {
        match self {
            EditorCommand::Undo => shortcuts::UNDO,
            EditorCommand::Redo => shortcuts::REDO,
            EditorCommand::Cut => shortcuts::CUT,
            EditorCommand::Copy => shortcuts::COPY,
            EditorCommand::Paste => shortcuts::PASTE,
            EditorCommand::Find => shortcuts::FIND,
            EditorCommand::Replace => shortcuts::REPLACE,
            EditorCommand::GotoLine => shortcuts::GOTO_LINE,
            EditorCommand::ToggleComment => shortcuts::TOGGLE_COMMENT,
        }
    }

    /// Menu label.
    pub fn label(self) -> &'static str {
        match self {
            EditorCommand::Undo => "Undo",
            EditorCommand::Redo => "Redo",
            EditorCommand::Cut => "Cut",
            EditorCommand::Copy => "Copy",
            EditorCommand::Paste => "Paste",
            EditorCommand::Find => "Find",
            EditorCommand::Replace => "Replace",
            EditorCommand::GotoLine => "Go to line…",
            EditorCommand::ToggleComment => "Toggle comment",
        }
    }

    /// Menu tooltip.
    pub fn tooltip(self) -> &'static str {
        match self {
            EditorCommand::Undo => "Undo the last edit in the editor.",
            EditorCommand::Redo => "Redo the last edit you undid in the editor.",
            EditorCommand::Cut => "Cut the selected text in the editor.",
            EditorCommand::Copy => "Copy the selected text in the editor.",
            EditorCommand::Paste => "Paste into the editor.",
            EditorCommand::Find => "Find text in the source (opens the editor's find bar).",
            EditorCommand::Replace => "Find and replace text in the source.",
            EditorCommand::GotoLine => "Jump to a line number in the editor.",
            EditorCommand::ToggleComment => {
                "Comment out the selected lines (or the line with the text cursor) with #, or uncomment them."
            }
        }
    }

    /// The request the editor panel carries out for this command.
    pub fn request(self) -> EditorRequest {
        match self {
            EditorCommand::Undo => EditorRequest::Undo,
            EditorCommand::Redo => EditorRequest::Redo,
            EditorCommand::Cut => EditorRequest::Cut,
            EditorCommand::Copy => EditorRequest::Copy,
            EditorCommand::Paste => EditorRequest::Paste,
            EditorCommand::Find => EditorRequest::Find,
            EditorCommand::Replace => EditorRequest::Replace,
            EditorCommand::GotoLine => EditorRequest::GotoLine,
            EditorCommand::ToggleComment => EditorRequest::ToggleComment,
        }
    }
}

/// View › text size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontChange {
    Larger,
    Smaller,
    Reset,
}

/// Boolean settings offered directly in the Settings menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingToggle {
    DelaySlots,
    Pseudo,
    StartAtMain,
    AutoAssemble,
    SelfModifying,
    RegNames,
    HighlightChanges,
}

/// The state of the last assembly, for the header and menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsmState {
    NotAssembled,
    Ok {
        warnings: usize,
    },
    Failed {
        errors: usize,
        warnings: usize,
        missing_include: bool,
    },
    /// Assembled, but the source changed since.
    Stale {
        edits: usize,
    },
}

/// What the menus and toolbar need to know to enable their items.
#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    /// Continuous execution is active.
    pub running: bool,
    /// A program is loaded (not idle).
    pub loaded: bool,
    /// The program finished or crashed.
    pub halted: bool,
    /// The program is blocked on input.
    pub waiting: bool,
    /// Step back has something to undo.
    pub can_undo: bool,
    /// Undo history is enabled (history limit > 0).
    pub history_enabled: bool,
    /// The editor contains some text.
    pub has_source: bool,
    /// Run/Step assemble modified source automatically.
    pub auto_assemble: bool,
    /// Number of breakpoints set.
    pub breakpoints: usize,
    /// Delay slots are simulated.
    pub delay_slots: bool,
    /// Run speed (instructions/second, 0 = max).
    pub speed: u32,
    /// The status chip.
    pub status: StatusKind,
    /// The editor's cursor line is known (for Run to cursor).
    pub cursor_known: bool,
    /// The stage shown.
    pub stage: Stage,
    /// The document is blank.
    pub doc_empty: bool,
    /// The editor can undo an edit.
    pub edit_can_undo: bool,
    /// The editor can redo an edit.
    pub edit_can_redo: bool,
    /// The editor has a text selection.
    pub edit_has_selection: bool,
    /// The last assembly.
    pub asm: AsmState,
    /// Steps Back can undo.
    pub history_len: usize,
    /// The step-back history limit.
    pub history_limit: usize,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            running: false,
            loaded: false,
            halted: false,
            waiting: false,
            can_undo: false,
            history_enabled: true,
            has_source: false,
            auto_assemble: true,
            breakpoints: 0,
            delay_slots: false,
            speed: 0,
            status: StatusKind::Idle,
            cursor_known: false,
            stage: Stage::Write,
            doc_empty: true,
            edit_can_undo: false,
            edit_can_redo: false,
            edit_has_selection: false,
            asm: AsmState::NotAssembled,
            history_len: 0,
            history_limit: 0,
        }
    }
}

impl UiState {
    /// There is a program to execute (or one will be assembled automatically).
    fn executable(&self) -> bool {
        self.loaded || (self.auto_assemble && self.has_source)
    }

    /// Run (F5) does something: start, continue, or, once the program has
    /// finished, run it again (Reset + Run, PLAN D4).
    pub fn can_run(&self) -> bool {
        !self.running && self.executable()
    }

    /// "Run again" once the program has finished (F5 = Reset + Run, D4),
    /// "Continue" once execution has started, "Run" before.
    pub fn run_label(&self) -> &'static str {
        if self.halted {
            return "Run again";
        }
        match self.status {
            StatusKind::Paused | StatusKind::PausedAtBreakpoint | StatusKind::WaitingForInput => "Continue",
            _ => "Run",
        }
    }

    pub fn run_disabled_reason(&self) -> &'static str {
        if self.running { "The program is already running." } else { "Assemble a program first (F3)." }
    }

    pub fn can_pause(&self) -> bool {
        self.running
    }

    pub fn can_step(&self) -> bool {
        !self.running && !self.halted && !self.waiting && self.executable()
    }

    /// Step Over / Step Out are available exactly when Step is.
    pub fn can_step_over(&self) -> bool {
        self.can_step()
    }

    pub fn step_disabled_reason(&self) -> &'static str {
        if self.running {
            "Pause the program (F6) before stepping."
        } else if self.halted {
            "The program has finished. Press Reset (F12) to start again, or Step Back (F8)."
        } else if self.waiting {
            "The program is waiting for input: type it in the Console (or answer the dialog)."
        } else {
            "Assemble a program first (F3)."
        }
    }

    pub fn can_step_back(&self) -> bool {
        !self.running && self.can_undo
    }

    pub fn step_back_disabled_reason(&self) -> &'static str {
        if self.running {
            "Pause the program (F6) before stepping back."
        } else if !self.history_enabled {
            "Step back is off: set a history limit above 0 in Settings."
        } else {
            "Nothing to undo yet: no instruction has been executed."
        }
    }

    pub fn can_reset(&self) -> bool {
        self.loaded
    }

    pub fn can_export(&self) -> bool {
        self.loaded || self.has_source
    }

    /// Exports of the machine's current state (memory, registers) need a loaded program.
    pub fn can_export_state(&self) -> bool {
        self.loaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ready() -> UiState {
        UiState { loaded: true, has_source: true, status: StatusKind::Ready, ..Default::default() }
    }

    #[test]
    fn idle_with_source_can_auto_assemble() {
        let s = UiState { has_source: true, ..Default::default() };
        assert!(s.can_run() && s.can_step());
        assert!(!s.can_reset());
        assert!(s.can_export() && !s.can_export_state(), "memory exports need a loaded program");
        assert!(ready().can_export_state());
        let s = UiState { has_source: true, auto_assemble: false, ..Default::default() };
        assert!(!s.can_run() && !s.can_step());
        assert_eq!(s.run_disabled_reason(), "Assemble a program first (F3).");
    }

    #[test]
    fn running_disables_stepping() {
        let s = UiState { running: true, status: StatusKind::Running, ..ready() };
        assert!(!s.can_run() && s.can_pause() && !s.can_step() && !s.can_step_back() && !s.can_step_over());
        assert!(ready().can_step_over() && !UiState { waiting: true, ..ready() }.can_step_over());
        assert!(s.step_disabled_reason().contains("Pause"));
    }

    /// Deliberately changed in SHELL (D4): F5 on a finished program runs it
    /// again, so Run stays enabled and is labelled "Run again".
    #[test]
    fn halted_and_waiting() {
        let s = UiState { halted: true, can_undo: true, status: StatusKind::Finished(0), ..ready() };
        assert!(s.can_run() && !s.can_step() && s.can_step_back() && s.can_reset());
        assert_eq!(s.run_label(), "Run again");
        let crashed = UiState { halted: true, status: StatusKind::Error, ..ready() };
        assert!(crashed.can_run() && crashed.run_label() == "Run again");
        assert!(!UiState { running: true, ..s.clone() }.can_run());
        assert_eq!(UiState { running: true, ..s }.run_disabled_reason(), "The program is already running.");
        let s = UiState { waiting: true, status: StatusKind::WaitingForInput, ..ready() };
        assert!(s.can_run() && !s.can_step());
        assert_eq!(s.run_label(), "Continue");
        assert!(s.step_disabled_reason().contains("waiting"));
    }

    #[test]
    fn step_back_reasons() {
        let s = UiState { history_enabled: false, ..ready() };
        assert!(!s.can_step_back());
        assert!(s.step_back_disabled_reason().contains("history limit"));
        assert!(ready().step_back_disabled_reason().contains("Nothing to undo"));
        assert_eq!(ready().run_label(), "Run");
        let paused = UiState { status: StatusKind::PausedAtBreakpoint, ..ready() };
        assert_eq!(paused.run_label(), "Continue");
    }

    #[test]
    fn editor_commands_map_to_editor_shortcuts_and_requests() {
        assert_eq!(EditorCommand::Find.shortcut(), shortcuts::FIND);
        assert_eq!(EditorCommand::ToggleComment.shortcut(), shortcuts::TOGGLE_COMMENT);
        let expected = [
            (EditorCommand::Undo, EditorRequest::Undo),
            (EditorCommand::Redo, EditorRequest::Redo),
            (EditorCommand::Cut, EditorRequest::Cut),
            (EditorCommand::Copy, EditorRequest::Copy),
            (EditorCommand::Paste, EditorRequest::Paste),
            (EditorCommand::Find, EditorRequest::Find),
            (EditorCommand::Replace, EditorRequest::Replace),
            (EditorCommand::GotoLine, EditorRequest::GotoLine),
            (EditorCommand::ToggleComment, EditorRequest::ToggleComment),
        ];
        assert_eq!(expected.len(), EditorCommand::ALL.len());
        for (cmd, req) in expected {
            assert_eq!(cmd.request(), req, "{cmd:?}");
        }
        for c in EditorCommand::ALL {
            assert!(!c.label().is_empty());
            assert!(!c.tooltip().is_empty());
        }
        assert_eq!((EditorCommand::Find.label(), EditorCommand::Replace.label()), ("Find", "Replace"));
    }
}
