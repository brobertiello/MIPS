//! Keyboard shortcuts handled by the application shell, plus the full list
//! shown in Help ▸ Keyboard shortcuts (including the editor's own keys).

use crate::commands::EditorCommand;
use eframe::egui::{Context, Event, InputState, Key, KeyboardShortcut, ModifierNames, Modifiers};

const CTRL: Modifiers = Modifiers::COMMAND;
const CTRL_SHIFT: Modifiers = Modifiers { shift: true, ..Modifiers::COMMAND };

pub const ASSEMBLE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F3);
pub const RUN: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F5);
pub const PAUSE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F6);
pub const STEP: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F7);
pub const STEP_OVER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F10);
pub const STEP_OUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F11);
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
pub const CUT: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::X);
pub const COPY: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::C);
pub const PASTE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::V);
pub const FIND: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::F);
pub const REPLACE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::H);
pub const GOTO_LINE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::G);
pub const TOGGLE_COMMENT: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Slash);

/// Editor shortcuts the shell sends to the editor when the stage is not Write
/// (PLAN D62; SHELL wires them). They are not in [`SHELL`]: in Write the editor
/// handles them itself.
pub const EDITOR_KEYS: [(KeyboardShortcut, EditorCommand); 4] = [
    (FIND, EditorCommand::Find),
    (REPLACE, EditorCommand::Replace),
    (GOTO_LINE, EditorCommand::GotoLine),
    (TOGGLE_COMMENT, EditorCommand::ToggleComment),
];

/// A command bound to a shell shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShellKey {
    Assemble,
    Run,
    Pause,
    Step,
    StepOver,
    StepOut,
    StepBack,
    ToggleBreakpoint,
    Reset,
    New,
    Open,
    Save,
    SaveAs,
}

/// Shell shortcuts, in the order their commands run when several are pressed
/// in one frame. Modifiers must match exactly (see [`consume`]).
pub const SHELL: [(ShellKey, KeyboardShortcut); 13] = [
    (ShellKey::SaveAs, SAVE_AS),
    (ShellKey::Save, SAVE),
    (ShellKey::New, NEW),
    (ShellKey::Open, OPEN),
    (ShellKey::Assemble, ASSEMBLE),
    (ShellKey::Run, RUN),
    (ShellKey::Pause, PAUSE),
    (ShellKey::Step, STEP),
    (ShellKey::StepOver, STEP_OVER),
    (ShellKey::StepOut, STEP_OUT),
    (ShellKey::StepBack, STEP_BACK),
    (ShellKey::ToggleBreakpoint, TOGGLE_BREAKPOINT),
    (ShellKey::Reset, RESET),
];

/// Remove the shell's shortcuts from this frame's input and return the
/// commands, in [`SHELL`] order (each at most once per frame).
///
/// Unlike `InputState::consume_shortcut`, which ignores extra Shift and Alt,
/// the modifiers must match exactly: Shift+F5 or Alt+F3 are not Run or
/// Assemble, and Ctrl+Shift+N is not New. (Ctrl and Cmd still match
/// [`Modifiers::COMMAND`] as usual.)
pub fn consume(input: &mut InputState) -> Vec<ShellKey> {
    SHELL
        .iter()
        .filter(|(_, sc)| {
            let before = input.events.len();
            input.events.retain(|e| {
                !matches!(e, Event::Key { key, modifiers, pressed: true, .. }
                    if *key == sc.logical_key && modifiers.matches_exact(sc.modifiers))
            });
            input.events.len() < before
        })
        .map(|(k, _)| *k)
        .collect()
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
            (STEP_OVER, "Step over: execute one instruction, running a call (jal, jalr, bal) to its return"),
            (STEP_OUT, "Step out: run until the current function returns to its caller"),
            (STEP_BACK, "Undo the last instruction (step back)"),
            (
                TOGGLE_BREAKPOINT,
                "Toggle a breakpoint on the editor's cursor line, the selected Text Segment row or the current \
                 instruction",
            ),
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

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn modifiers_must_match_exactly() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let shift = Modifiers::SHIFT;
        let alt = Modifiers::ALT;
        let variants = [
            press(Key::F5, shift),
            press(Key::F7, shift),
            press(Key::F3, alt),
            press(Key::F9, Modifiers { shift: true, alt: true, ..Modifiers::NONE }),
            press(Key::F12, ctrl),
            press(Key::N, Modifiers { shift: true, ..ctrl }),
            press(Key::O, Modifiers { shift: true, ..ctrl }),
            press(Key::S, Modifiers { alt: true, ..ctrl }),
        ];
        let mut input = InputState::default();
        input.events = variants.to_vec();
        assert_eq!(consume(&mut input), vec![], "no shell command for a Shift/Alt variant");
        assert_eq!(input.events.len(), variants.len(), "they are left for the panels");
        // The exact shortcuts still work, Ctrl+Shift+S being Save As only.
        let mut input = InputState::default();
        input.events = vec![press(Key::S, Modifiers { shift: true, ..ctrl }), press(Key::F5, Modifiers::NONE)];
        assert_eq!(consume(&mut input), vec![ShellKey::SaveAs, ShellKey::Run]);
        let mut input = InputState::default();
        input.events = vec![press(Key::S, ctrl), press(Key::S, ctrl)];
        assert_eq!(consume(&mut input), vec![ShellKey::Save], "once per frame");
        assert!(input.events.is_empty());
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
        assert_eq!(text(&ctx, &STEP_OVER), "F10");
        assert_eq!(text(&ctx, &STEP_OUT), "F11");
    }

    #[test]
    fn consume_takes_only_shell_keys() {
        let mut input = InputState::default();
        let key = press;
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let editor_keys = [Key::F, Key::H, Key::G, Key::Slash, Key::Z, Key::Y];
        input.events = vec![
            key(Key::F11, Modifiers::NONE),
            key(Key::F7, Modifiers::NONE),
            key(Key::S, Modifiers { shift: true, ..ctrl }),
            key(Key::F10, Modifiers::NONE),
        ];
        input.events.extend(editor_keys.iter().map(|&k| key(k, ctrl)));
        let got = consume(&mut input);
        assert_eq!(got, vec![ShellKey::SaveAs, ShellKey::Step, ShellKey::StepOver, ShellKey::StepOut]);
        // Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/, Ctrl+Z and Ctrl+Y are left for the editor, which handles them.
        assert_eq!(input.events.len(), editor_keys.len());
    }
}
