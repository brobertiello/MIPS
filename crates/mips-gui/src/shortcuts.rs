//! Keyboard shortcuts handled by the application shell, plus the full list
//! shown in Help ▸ Keyboard shortcuts (including the editor's own keys).

use eframe::egui::{Context, InputState, Key, KeyboardShortcut, ModifierNames, Modifiers};

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

pub const ASSEMBLE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F3);
pub const RUN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F5);
pub const PAUSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F6);
pub const STEP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F7);
pub const STEP_BACK: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F8);
pub const TOGGLE_BREAKPOINT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F9);
pub const RESET: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F12);
pub const NEW: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::N);
pub const OPEN: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::O);
pub const SAVE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::S);
pub const SAVE_AS: KeyboardShortcut = KeyboardShortcut::new(CTRL_SHIFT, Key::S);

// Handled by the editor panel (listed for the menus and the help window).
pub const UNDO: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Z);
pub const REDO: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Y);
pub const FIND: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::F);
pub const REPLACE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::H);
pub const GOTO_LINE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::G);
pub const TOGGLE_COMMENT: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Slash);

/// A command bound to a shell shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellKey {
    Assemble,
    Run,
    Pause,
    Step,
    StepBack,
    ToggleBreakpoint,
    Reset,
    New,
    Open,
    Save,
    SaveAs,
}

/// Shell shortcuts in the order they must be checked: `consume_shortcut`
/// ignores extra Shift, so Ctrl+Shift+S has to be tested before Ctrl+S.
pub const SHELL: [(ShellKey, KeyboardShortcut); 11] = [
    (ShellKey::SaveAs, SAVE_AS),
    (ShellKey::Save, SAVE),
    (ShellKey::New, NEW),
    (ShellKey::Open, OPEN),
    (ShellKey::Assemble, ASSEMBLE),
    (ShellKey::Run, RUN),
    (ShellKey::Pause, PAUSE),
    (ShellKey::Step, STEP),
    (ShellKey::StepBack, STEP_BACK),
    (ShellKey::ToggleBreakpoint, TOGGLE_BREAKPOINT),
    (ShellKey::Reset, RESET),
];

/// Remove the shell's shortcuts from this frame's input and return the
/// commands, in [`SHELL`] order (each at most once per frame).
pub fn consume(input: &mut InputState) -> Vec<ShellKey> {
    SHELL.iter().filter(|(_, sc)| input.consume_shortcut(sc)).map(|(k, _)| *k).collect()
}

/// Display text such as `Ctrl+Shift+S`, `Ctrl+/` or `F5`, using the platform's
/// modifier names and symbols for punctuation keys.
pub fn text(ctx: &Context, shortcut: &KeyboardShortcut) -> String {
    if ctx.os().is_mac() {
        return ctx.format_shortcut(shortcut);
    }
    shortcut.format(&ModifierNames { is_short: true, ..ModifierNames::NAMES }, false)
}

/// Group of rows in the shortcuts help window.
pub struct HelpSection {
    pub title: &'static str,
    pub rows: &'static [(KeyboardShortcut, &'static str)],
}

/// Everything listed in Help ▸ Keyboard shortcuts.
pub const HELP: [HelpSection; 3] = [
    HelpSection {
        title: "Running programs",
        rows: &[
            (ASSEMBLE, "Assemble the program in the editor"),
            (RUN, "Run, or continue after a pause or breakpoint"),
            (PAUSE, "Pause a running program"),
            (STEP, "Execute one instruction"),
            (STEP_BACK, "Undo the last instruction (step back)"),
            (TOGGLE_BREAKPOINT, "Toggle a breakpoint on the editor's cursor line (or on the current instruction)"),
            (RESET, "Reset the program to its starting state"),
        ],
    },
    HelpSection {
        title: "Files",
        rows: &[(NEW, "New file"), (OPEN, "Open a file"), (SAVE, "Save"), (SAVE_AS, "Save under a new name")],
    },
    HelpSection {
        title: "Editing (in the editor)",
        rows: &[
            (UNDO, "Undo"),
            (REDO, "Redo"),
            (FIND, "Find"),
            (REPLACE, "Find and replace"),
            (GOTO_LINE, "Go to line"),
            (TOGGLE_COMMENT, "Comment / uncomment the selected lines"),
        ],
    },
];

/// Modifiers for a synthesized Ctrl/Cmd key press on this platform.
pub fn command_modifiers(is_mac: bool) -> Modifiers {
    if is_mac {
        Modifiers { mac_cmd: true, command: true, ..Modifiers::NONE }
    } else {
        Modifiers { ctrl: true, command: true, ..Modifiers::NONE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn shell_shortcuts_are_unique() {
        let mut seen = HashSet::new();
        for (_, sc) in SHELL {
            assert!(seen.insert(sc), "duplicate shortcut {sc:?}");
        }
        let keys: HashSet<ShellKey> = SHELL.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys.len(), SHELL.len());
    }

    #[test]
    fn save_as_is_checked_before_save() {
        let save_as = SHELL.iter().position(|(k, _)| *k == ShellKey::SaveAs).unwrap();
        let save = SHELL.iter().position(|(k, _)| *k == ShellKey::Save).unwrap();
        assert!(save_as < save);
    }

    #[test]
    fn help_lists_every_shell_shortcut_once() {
        let listed: Vec<KeyboardShortcut> = HELP.iter().flat_map(|s| s.rows.iter().map(|r| r.0)).collect();
        for (_, sc) in SHELL {
            assert_eq!(listed.iter().filter(|&&l| l == sc).count(), 1, "{sc:?}");
        }
        let unique: HashSet<_> = listed.iter().collect();
        assert_eq!(unique.len(), listed.len(), "help rows must not repeat");
    }

    #[test]
    fn formats_shortcuts() {
        let ctx = Context::default();
        assert_eq!(text(&ctx, &RUN), "F5");
        assert_eq!(text(&ctx, &SAVE_AS), "Ctrl+Shift+S");
        assert_eq!(text(&ctx, &TOGGLE_COMMENT), "Ctrl+/");
        assert_eq!(text(&ctx, &TOGGLE_BREAKPOINT), "F9");
    }

    #[test]
    fn consume_takes_only_shell_keys() {
        let mut input = InputState::default();
        let key = |key: Key, modifiers: Modifiers| eframe::egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let ctrl = command_modifiers(false);
        input.events = vec![
            key(Key::F7, Modifiers::NONE),
            key(Key::S, Modifiers { shift: true, ..ctrl }),
            key(Key::F, ctrl),
            key(Key::Z, ctrl),
        ];
        let got = consume(&mut input);
        assert_eq!(got, vec![ShellKey::SaveAs, ShellKey::Step]);
        // Editor keys are left for the editor.
        assert_eq!(input.events.len(), 2);
    }

    #[test]
    fn command_modifiers_per_platform() {
        assert!(command_modifiers(false).ctrl && command_modifiers(false).command);
        assert!(command_modifiers(true).mac_cmd && !command_modifiers(true).ctrl);
    }
}
