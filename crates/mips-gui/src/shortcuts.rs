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
/// Ctrl+1 / Ctrl+2 / Ctrl+3: show the Write, Assemble or Run stage (PLAN D8).
pub const STAGE_WRITE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Num1);
pub const STAGE_ASSEMBLE: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Num2);
pub const STAGE_RUN: KeyboardShortcut = KeyboardShortcut::new(CTRL, Key::Num3);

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
/// F1: the reference for the word at the editor's caret (in Write, the editor
/// handles it); in Assemble and Run the shell opens the Reference window (D10, D62).
pub const REFERENCE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::NONE, Key::F1);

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
    StageWrite,
    StageAssemble,
    StageRun,
}

/// Shell shortcuts, in the order their commands run when several are pressed
/// in one frame. Modifiers must match exactly (see [`consume`]).
pub const SHELL: [(ShellKey, KeyboardShortcut); 16] = [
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
    (ShellKey::StageWrite, STAGE_WRITE),
    (ShellKey::StageAssemble, STAGE_ASSEMBLE),
    (ShellKey::StageRun, STAGE_RUN),
];

/// Remove the shell's shortcuts from this frame's input and return the
/// commands, in [`SHELL`] order (each at most once per frame).
///
/// Unlike `InputState::consume_shortcut`, which ignores extra Shift and Alt,
/// the modifiers must match exactly: Shift+F5 or Alt+F3 are not Run or
/// Assemble, and Ctrl+Shift+N is not New. (Ctrl and Cmd still match
/// [`Modifiers::COMMAND`] as usual.)
pub fn consume(input: &mut InputState) -> Vec<ShellKey> {
    SHELL.iter().filter(|(_, sc)| consume_exact(input, sc)).map(|(k, _)| *k).collect()
}

/// Remove the editor shortcuts of [`EDITOR_KEYS`] (Ctrl+F, Ctrl+H, Ctrl+G,
/// Ctrl+/) from this frame's input and return their commands, in that order.
/// The shell calls it only outside the Write stage (PLAN D62): there it
/// switches to Write and sends the request; in Write the editor handles the
/// keys itself. Modifiers must match exactly, as in [`consume`].
pub fn consume_editor_keys(input: &mut InputState) -> Vec<EditorCommand> {
    EDITOR_KEYS.iter().filter(|(sc, _)| consume_exact(input, sc)).map(|(_, c)| *c).collect()
}

/// Remove every press of `sc` (exact modifiers) from the input; whether there was one.
pub fn consume_exact(input: &mut InputState, sc: &KeyboardShortcut) -> bool {
    let before = input.events.len();
    input.events.retain(|e| {
        !matches!(e, Event::Key { key, modifiers, pressed: true, .. }
            if *key == sc.logical_key && modifiers.matches_exact(sc.modifiers))
    });
    input.events.len() < before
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
pub const HELP: [HelpSection; 4] = [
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
        title: "Stages",
        rows: &[
            (STAGE_WRITE, "Switch to Write (stage 1)"),
            (STAGE_ASSEMBLE, "Switch to Assemble (stage 2)"),
            (STAGE_RUN, "Switch to Run (stage 3)"),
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
            (REFERENCE, "Reference for the word at the cursor (in Assemble and Run: the Reference window)"),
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
    fn stage_keys_are_ctrl_digits_with_exact_modifiers() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let mut input = InputState::default();
        input.events = vec![
            press(Key::Num3, ctrl),
            press(Key::Num1, Modifiers { shift: true, ..ctrl }),
            press(Key::Num2, Modifiers { alt: true, ..ctrl }),
            press(Key::Num2, Modifiers::NONE),
            press(Key::Num1, ctrl),
        ];
        assert_eq!(consume(&mut input), vec![ShellKey::StageWrite, ShellKey::StageRun]);
        assert_eq!(input.events.len(), 3, "Ctrl+Shift+1, Ctrl+Alt+2 and a bare 2 are left alone");
        let stages = HELP.iter().find(|s| s.title == "Stages").expect("a Stages section");
        let rows: Vec<&str> = stages.rows.iter().map(|r| r.1).collect();
        assert_eq!(rows, ["Switch to Write (stage 1)", "Switch to Assemble (stage 2)", "Switch to Run (stage 3)"]);
        assert_eq!(text(&Context::default(), &STAGE_ASSEMBLE), "Ctrl+2");
    }

    #[test]
    fn editor_keys_are_consumed_only_when_asked() {
        let ctrl = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
        let mut input = InputState::default();
        input.events = vec![
            press(Key::Slash, ctrl),
            press(Key::F, Modifiers { shift: true, ..ctrl }),
            press(Key::G, ctrl),
            press(Key::Z, ctrl),
            press(Key::F, ctrl),
            press(Key::H, ctrl),
        ];
        // The shell keys never include them.
        assert!(consume(&mut input).is_empty());
        assert_eq!(input.events.len(), 6);
        let got = consume_editor_keys(&mut input);
        assert_eq!(
            got,
            vec![EditorCommand::Find, EditorCommand::Replace, EditorCommand::GotoLine, EditorCommand::ToggleComment]
        );
        assert_eq!(input.events.len(), 2, "Ctrl+Shift+F and Ctrl+Z stay for the panels");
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
