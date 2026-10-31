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

/// Display text such as `Ctrl+⇧+S`, `Ctrl+/` or `F5`, using the platform's
/// modifier names and symbols for punctuation keys. Shift is the ⇧ arrow
/// (WN §1.3, R60): no font has it, so the text is painted with
/// `wb::text::glyph_text` / `label_with_glyphs`, which draw `Icon::Shift`.
pub fn text(ctx: &Context, shortcut: &KeyboardShortcut) -> String {
    if ctx.os().is_mac() {
        return ctx.format_shortcut(shortcut);
    }
    shortcut.format(&ModifierNames { is_short: true, shift: "\u{21e7}", ..ModifierNames::NAMES }, false)
}

/// F1: help for the word under the editor's caret, as Help ▸ Keyboard
/// shortcuts lists it (the editor handles it in Write; see [`REFERENCE`]).
pub const HELP_WORD: KeyboardShortcut = REFERENCE;

/// One row of Help ▸ Keyboard shortcuts (WN §12): the keys (two keys that
/// share their modifiers show as one chip, "Ctrl+Z / Y"; none = done from a
/// menu), the short label and the longer explanation shown on hover.
#[derive(Clone, Copy, Debug)]
pub struct HelpRow {
    pub keys: &'static [KeyboardShortcut],
    pub label: &'static str,
    pub hover: &'static str,
}

const fn row(keys: &'static [KeyboardShortcut], label: &'static str, hover: &'static str) -> HelpRow {
    HelpRow { keys, label, hover }
}

/// A titled group of rows in the shortcuts window.
pub struct HelpSection {
    pub title: &'static str,
    pub rows: &'static [HelpRow],
}

/// Everything listed in Help ▸ Keyboard shortcuts, in the window's order:
/// RUN, FILE & EDIT, HELP (the third column) and STAGES (below HELP).
pub const HELP: [HelpSection; 4] = [
    HelpSection {
        title: "RUN",
        rows: &[
            row(&[ASSEMBLE], "Assemble", "Assemble the program in the editor"),
            row(
                &[RUN],
                "Continue",
                "Run, or continue after a pause or breakpoint (when the program has ended: run it again)",
            ),
            row(&[PAUSE], "Pause", "Pause a running program"),
            row(&[STEP], "Step", "Execute one instruction"),
            row(&[STEP_BACK], "Step back", "Undo the last instruction (step back)"),
            row(
                &[TOGGLE_BREAKPOINT],
                "Toggle breakpoint",
                "Toggle a breakpoint on the editor's cursor line, the selected Text Segment row or the current \
                 instruction",
            ),
            row(&[STEP_OVER], "Step over", "Execute one instruction, running a call (jal, jalr, bal) to its return"),
            row(&[STEP_OUT], "Step out", "Run until the current function returns to its caller"),
            row(&[RESET], "Reset", "Reset the program to its starting state"),
        ],
    },
    HelpSection {
        title: "FILE & EDIT",
        rows: &[
            row(&[NEW], "New", "New file"),
            row(&[OPEN], "Open", "Open a file"),
            row(&[SAVE], "Save", "Save"),
            row(&[SAVE_AS], "Save as", "Save under a new name"),
            row(&[UNDO, REDO], "Undo / Redo", "Undo or redo an edit in the editor"),
            row(&[FIND], "Find", "Find in the editor"),
            row(&[REPLACE], "Replace", "Find and replace in the editor"),
            row(&[GOTO_LINE], "Go to line", "Go to a line of the editor"),
            row(&[TOGGLE_COMMENT], "Comment line", "Comment / uncomment the selected lines"),
        ],
    },
    HelpSection {
        title: "HELP",
        rows: &[
            row(
                &[HELP_WORD],
                "Help for the word under the cursor",
                "Reference for the word at the cursor (in Assemble and Run: the Reference window)",
            ),
            row(&[], "Text size: View ▸ Larger / Smaller", "Change the text size from the app menu (View)"),
        ],
    },
    HelpSection {
        title: "STAGES",
        rows: &[
            row(&[STAGE_WRITE], "Switch to Write (stage 1)", "Show the Write stage: the editor"),
            row(&[STAGE_ASSEMBLE], "Switch to Assemble (stage 2)", "Show the Assemble stage: the listing"),
            row(&[STAGE_RUN], "Switch to Run (stage 3)", "Show the Run stage: the code view, registers and machine"),
        ],
    },
];

/// The chip text of a help row: one shortcut as [`text`] gives it; two that
/// share their modifiers as "Ctrl+Z / Y" (the second without the shared
/// prefix); others joined with " / "; none: empty.
pub fn keys_text(ctx: &Context, keys: &[KeyboardShortcut]) -> String {
    let Some((first, rest)) = keys.split_first() else {
        return String::new();
    };
    let lead = text(ctx, first);
    let mut out = lead.clone();
    for sc in rest {
        let t = text(ctx, sc);
        let shared = if sc.modifiers == first.modifiers && sc.modifiers != Modifiers::NONE {
            let same = lead.char_indices().zip(t.chars()).take_while(|((_, a), b)| a == b).last();
            same.map_or(0, |((i, c), _)| i + c.len_utf8())
        } else {
            0
        };
        out.push_str(" / ");
        out.push_str(&t[shared..]);
    }
    out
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
        let listed: Vec<KeyboardShortcut> =
            HELP.iter().flat_map(|s| s.rows.iter().flat_map(|r| r.keys.iter().copied())).collect();
        for (_, sc) in SHELL {
            assert_eq!(listed.iter().filter(|&&l| l == sc).count(), 1, "{sc:?}");
        }
        let unique: HashSet<_> = listed.iter().collect();
        assert_eq!(unique.len(), listed.len(), "help rows must not repeat");
        // The editor's keys and F1 are listed too.
        for (sc, _) in EDITOR_KEYS {
            assert!(listed.contains(&sc), "{sc:?}");
        }
        assert!(listed.contains(&UNDO) && listed.contains(&REDO) && listed.contains(&HELP_WORD));
    }

    /// The window's sections (WN §12): RUN, FILE & EDIT, HELP and STAGES, in
    /// the boards' order and wording; every row explains itself on hover.
    #[test]
    fn help_sections_follow_the_board() {
        let titles: Vec<&str> = HELP.iter().map(|s| s.title).collect();
        assert_eq!(titles, ["RUN", "FILE & EDIT", "HELP", "STAGES"]);
        let labels = |i: usize| HELP[i].rows.iter().map(|r| r.label).collect::<Vec<_>>();
        assert_eq!(
            labels(0),
            [
                "Assemble",
                "Continue",
                "Pause",
                "Step",
                "Step back",
                "Toggle breakpoint",
                "Step over",
                "Step out",
                "Reset"
            ]
        );
        assert_eq!(
            labels(1),
            ["New", "Open", "Save", "Save as", "Undo / Redo", "Find", "Replace", "Go to line", "Comment line"]
        );
        assert_eq!(labels(2), ["Help for the word under the cursor", "Text size: View ▸ Larger / Smaller"]);
        let keys = |i: usize| HELP[0].rows.iter().map(|r| r.keys[0]).nth(i);
        assert_eq!(keys(0), Some(ASSEMBLE));
        assert_eq!(keys(8), Some(RESET));
        assert!(HELP[2].rows[1].keys.is_empty(), "text size is done from the menu");
        for row in HELP.iter().flat_map(|s| s.rows) {
            assert!(row.hover.len() > row.label.len() / 2 && !row.hover.is_empty(), "{}", row.label);
            assert!(!row.hover.contains("  ") && row.hover.trim() == row.hover, "one-line hover text: {}", row.hover);
        }
        assert_eq!(HELP_WORD, KeyboardShortcut::new(Modifiers::NONE, Key::F1));
    }

    #[test]
    fn combined_rows_share_their_modifiers() {
        let ctx = Context::default();
        assert_eq!(keys_text(&ctx, &[UNDO, REDO]), "Ctrl+Z / Y");
        assert_eq!(keys_text(&ctx, &[SAVE_AS]), "Ctrl+\u{21e7}+S");
        assert_eq!(keys_text(&ctx, &[STEP_OVER, STEP_OUT]), "F10 / F11", "no shared modifiers to drop");
        assert_eq!(keys_text(&ctx, &[SAVE, SAVE_AS]), "Ctrl+S / Ctrl+\u{21e7}+S");
        assert_eq!(keys_text(&ctx, &[]), "");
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
        let stages = HELP.iter().find(|s| s.title == "STAGES").expect("a STAGES section");
        let rows: Vec<&str> = stages.rows.iter().map(|r| r.label).collect();
        let keys: Vec<KeyboardShortcut> = stages.rows.iter().flat_map(|r| r.keys.iter().copied()).collect();
        assert_eq!(keys, [STAGE_WRITE, STAGE_ASSEMBLE, STAGE_RUN]);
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
        assert_eq!(text(&ctx, &SAVE_AS), "Ctrl+\u{21e7}+S");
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
