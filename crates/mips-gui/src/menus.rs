//! The app menu under the header's logo (File, Edit, Run, View, Settings and
//! Help) and the Export menu.
//!
//! Transitional (SHELL): today's six menus as submenus of the app menu, with
//! the workbench's rules: Edit ▸ Cut / Copy / Paste act on the editor (D58),
//! View holds the dock-group toggles and Go to panel by stage, and Theme lists
//! Light, Dark, Follow system and Phosphor. MENU builds the designed panel.

use crate::commands::{Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::examples::{EXAMPLES, Example};
use crate::export::ExportKind;
use crate::files::display_name;
use crate::panels::{Action, RefTarget, Tab};
use crate::run_loop::{SPEED_PRESETS, speed_label};
use crate::settings::{Settings, ThemeChoice};
use crate::shortcuts;
use crate::workbench::{Stage, Workbench};
use eframe::egui::{self, Button, KeyboardShortcut, Response};

/// Menu item labels that other parts of the UI refer to by name (tooltips
/// such as "Run › Clear All Breakpoints removes them"), so they never drift apart.
pub const CLEAR_BREAKPOINTS_LABEL: &str = "Clear All Breakpoints";
/// Help › Welcome tips.
pub const WELCOME_TIPS_LABEL: &str = "Welcome tips";
/// Run › Breakpoints….
pub const BREAKPOINTS_LABEL: &str = "Breakpoints…";
/// View › Statistics….
pub const STATISTICS_LABEL: &str = "Statistics…";

/// Read-only context for drawing the menus.
pub struct MenuCtx<'a> {
    pub state: &'a UiState,
    pub settings: &'a Settings,
    pub workbench: &'a Workbench,
    /// Breakpoints set (enabled and disabled).
    pub breakpoints: usize,
}

/// Examples grouped by category, in order of first appearance: `(category, indices)`.
pub fn example_categories(examples: &[Example]) -> Vec<(&'static str, Vec<usize>)> {
    let mut groups: Vec<(&'static str, Vec<usize>)> = Vec::new();
    for (i, ex) in examples.iter().enumerate() {
        match groups.iter_mut().find(|g| g.0 == ex.category) {
            Some(g) => g.1.push(i),
            None => groups.push((ex.category, vec![i])),
        }
    }
    groups
}

/// View ▸ Theme, in menu order.
pub const THEME_ROWS: [(ThemeChoice, &str); 4] = [
    (ThemeChoice::Light, "Light"),
    (ThemeChoice::Dark, "Dark"),
    (ThemeChoice::System, "Follow system"),
    (ThemeChoice::Phosphor, "Phosphor"),
];

/// The Edit menu's rows with their enabled state (SS §7.2, D58). Every row
/// acts on the editor and switches to Write first. Undo and Redo follow the
/// editor's history, Cut and Copy need an editor selection, Paste and the
/// find, go-to and comment rows are always available.
pub fn edit_rows(state: &UiState) -> Vec<(EditorCommand, bool)> {
    EditorCommand::ALL
        .into_iter()
        .map(|cmd| {
            let enabled = match cmd {
                EditorCommand::Undo => state.edit_can_undo,
                EditorCommand::Redo => state.edit_can_redo,
                EditorCommand::Cut | EditorCommand::Copy => state.edit_has_selection,
                EditorCommand::Paste
                | EditorCommand::Find
                | EditorCommand::Replace
                | EditorCommand::GotoLine
                | EditorCommand::ToggleComment => true,
            };
            (cmd, enabled)
        })
        .collect()
}

/// Run ▸ Run / Continue / Run again: once the program has finished, F5 runs
/// it again (Reset + Run, D4).
pub fn run_action(state: &UiState) -> Action {
    if state.halted { Action::RunAgain } else { Action::Run }
}

/// One-line description of a tab, used for tooltips.
pub fn tab_description(tab: Tab) -> &'static str {
    match tab {
        Tab::Editor => "Write and edit your assembly source code.",
        Tab::TextSegment => "The assembled program: address, machine code, real instruction and source of every word.",
        Tab::Inspector => "How the selected instruction is encoded: its fields, bits and meaning.",
        Tab::Registers => "The CPU registers: integer, floating-point and coprocessor 0.",
        Tab::Memory => "Memory contents as words, bytes or characters, plus a stack view.",
        Tab::Console => "The program's input and output (syscalls).",
        Tab::Messages => "Assembler errors and warnings, and messages from running the program.",
        Tab::Symbols => "Every label in the program and its address, with each data variable's type and current value.",
        Tab::Reference => "The built-in MIPS reference: instructions, directives, syscalls and tutorials.",
        Tab::Pipeline => "How the executed instructions flow through a 5-stage pipeline.",
        Tab::Bitmap => "A memory-mapped bitmap display: each word is one coloured unit.",
        Tab::Keyboard => "The memory-mapped keyboard and display device (MMIO).",
        Tab::Outline => "The program's sections, procedures and labels, as an outline.",
        Tab::Problems => "Errors, warnings and hints found while you write.",
        Tab::Examples => "Example programs to open and learn from.",
        Tab::Report => "The result of the last assembly: errors, warnings and what was built.",
        Tab::MemoryLayout => "Where the program's code and data sit in memory.",
        Tab::Encoding => "How the selected instruction is encoded: its fields and bits.",
        Tab::Code => "The program as it runs, with the current line and what each line did.",
        Tab::Machine => "The data path of the instruction at the PC: what it reads, computes and writes.",
        Tab::Devices => "The memory-mapped bitmap display and keyboard, side by side.",
        Tab::Fpu => "The floating-point registers (coprocessor 1).",
        Tab::Cp0 => "The coprocessor 0 registers: exception status, cause and EPC.",
        Tab::Stack => "The call frames and the words of the stack.",
        Tab::Variables => "The program's variables with their current values.",
    }
}

fn item(ui: &mut egui::Ui, enabled: bool, label: &str, shortcut: Option<&KeyboardShortcut>) -> egui::Response {
    let mut button = Button::new(label);
    if let Some(sc) = shortcut {
        button = button.shortcut_text(shortcuts::text(ui.ctx(), sc));
    }
    ui.add_enabled(enabled, button)
}

/// The app menu, opened by the header's logo button. Stub → MENU: today's
/// six menus as submenus.
pub fn app_menu(ui: &mut egui::Ui, logo: &Response, cx: &MenuCtx, out: &mut Vec<Command>) {
    // stub → MENU
    let _ = ui;
    egui::Popup::menu(logo).show(|ui| {
        file_menu(ui, cx, out);
        edit_menu(ui, cx, out);
        run_menu(ui, cx, out);
        view_menu(ui, cx, out);
        settings_menu(ui, cx, out);
        help_menu(ui, out);
    });
}

/// The Export menu, opened by the Assemble header's "Export dump…". Stub → MENU: the export rows.
pub fn export_menu(ui: &mut egui::Ui, anchor: &Response, cx: &MenuCtx, out: &mut Vec<Command>) {
    // stub → MENU
    let _ = ui;
    egui::Popup::menu(anchor).show(|ui| export_rows(ui, cx, out));
}

/// File › Export's rows.
fn export_rows(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    for (i, group) in ExportKind::MENU_GROUPS.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for &kind in *group {
            let (enabled, why) = if kind.uses_machine_state() {
                (m.state.can_export_state(), "Assemble the program (F3) first; this exports its current state.")
            } else {
                (m.state.can_export(), "Write a program first.")
            };
            let resp = ui
                .add_enabled(enabled, Button::new(kind.menu_label()))
                .on_hover_text(kind.tooltip())
                .on_disabled_hover_text(why);
            if resp.clicked() {
                out.push(Command::Export(kind));
            }
        }
    }
}

fn file_menu(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    ui.menu_button("File", |ui| {
        if item(ui, true, "New", Some(&shortcuts::NEW)).on_hover_text("Start a new program from a template.").clicked()
        {
            out.push(Command::Act(Action::NewFile));
        }
        if item(ui, true, "Open…", Some(&shortcuts::OPEN)).clicked() {
            out.push(Command::Act(Action::OpenFile));
        }
        ui.menu_button("Open Recent", |ui| {
            if m.settings.recent_files.is_empty() {
                ui.label(egui::RichText::new("No recent files").weak());
            }
            for path in &m.settings.recent_files {
                let exists = path.exists();
                let resp = ui.add_enabled(exists, Button::new(display_name(path)));
                let resp = if exists {
                    resp.on_hover_text(path.display().to_string())
                } else {
                    resp.on_disabled_hover_text(format!("{} (not found)", path.display()))
                };
                if resp.clicked() {
                    out.push(Command::Act(Action::OpenPath(path.clone())));
                }
            }
            ui.separator();
            if ui.add_enabled(!m.settings.recent_files.is_empty(), Button::new("Clear recent files")).clicked() {
                out.push(Command::ClearRecent);
            }
        });
        ui.menu_button("Examples", |ui| {
            for (category, indices) in example_categories(EXAMPLES) {
                ui.menu_button(category, |ui| {
                    for i in indices {
                        let ex = &EXAMPLES[i];
                        if ui.button(ex.title).on_hover_text(ex.description).clicked() {
                            out.push(Command::Act(Action::OpenExample(i)));
                        }
                    }
                });
            }
        });
        ui.separator();
        if item(ui, true, "Save", Some(&shortcuts::SAVE)).clicked() {
            out.push(Command::Act(Action::Save));
        }
        if item(ui, true, "Save As…", Some(&shortcuts::SAVE_AS)).clicked() {
            out.push(Command::Act(Action::SaveAs));
        }
        ui.menu_button("Export", |ui| export_rows(ui, m, out));
        ui.separator();
        if ui.button("Exit").clicked() {
            out.push(Command::Exit);
        }
    });
}

fn edit_menu(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    ui.menu_button("Edit", |ui| {
        for (cmd, enabled) in edit_rows(m.state) {
            if matches!(cmd, EditorCommand::Cut | EditorCommand::Find) {
                ui.separator();
            }
            let why = match cmd {
                EditorCommand::Cut | EditorCommand::Copy => "Select some text in the editor first.",
                _ => "Nothing to undo or redo in the editor.",
            };
            if item(ui, enabled, cmd.label(), Some(&cmd.shortcut()))
                .on_hover_text(cmd.tooltip())
                .on_disabled_hover_text(why)
                .clicked()
            {
                out.push(Command::Editor(cmd));
            }
        }
    });
}

fn run_menu(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    let st = m.state;
    ui.menu_button("Run", |ui| {
        if item(ui, true, "Assemble", Some(&shortcuts::ASSEMBLE)).clicked() {
            out.push(Command::Act(Action::Assemble));
        }
        if item(ui, st.can_run(), st.run_label(), Some(&shortcuts::RUN))
            .on_disabled_hover_text(st.run_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(run_action(st)));
        }
        if item(ui, st.can_pause(), "Pause", Some(&shortcuts::PAUSE)).clicked() {
            out.push(Command::Act(Action::Pause));
        }
        if item(ui, st.can_step(), "Step", Some(&shortcuts::STEP))
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::Step));
        }
        if item(ui, st.can_step_over(), "Step Over", Some(&shortcuts::STEP_OVER))
            .on_hover_text(
                "Execute one instruction, but run a call (jal, jalr, bal, bgezal, bltzal) all the way until it \
                 returns, stopping at the instruction after it. Breakpoints inside the call still stop it.",
            )
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepOver));
        }
        if item(ui, st.can_step_over(), "Step Out", Some(&shortcuts::STEP_OUT))
            .on_hover_text(
                "Run until the function executing now returns (its jr $ra), stopping in the caller just after \
                 the call. Breakpoints still stop it.",
            )
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepOut));
        }
        if item(ui, st.can_step_back(), "Step Back", Some(&shortcuts::STEP_BACK))
            .on_disabled_hover_text(st.step_back_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepBack));
        }
        if item(ui, st.can_reset(), "Reset", Some(&shortcuts::RESET)).clicked() {
            out.push(Command::Act(Action::Reset));
        }
        ui.separator();
        if item(ui, true, "Toggle Breakpoint", Some(&shortcuts::TOGGLE_BREAKPOINT))
            .on_hover_text(
                "Toggle a breakpoint on the line with the editor's text cursor (when the Editor tab is \
                 showing), on the selected row (when the Text Segment tab is showing), otherwise on the \
                 current instruction (the PC).",
            )
            .clicked()
        {
            out.push(Command::ToggleBreakpointHere);
        }
        if item(ui, st.can_run() && !st.halted && st.cursor_known, "Run to Cursor", None)
            .on_hover_text("Run until execution reaches the line with the editor's text cursor.")
            .on_disabled_hover_text(if st.cursor_known {
                st.run_disabled_reason()
            } else {
                "Click on a line in the editor first."
            })
            .clicked()
        {
            out.push(Command::RunToCursor);
        }
        if item(ui, true, BREAKPOINTS_LABEL, None)
            .on_hover_text("List every breakpoint with its address, label and source line; go to or remove them.")
            .clicked()
        {
            out.push(Command::Act(Action::ShowBreakpoints));
        }
        let clear = format!("{CLEAR_BREAKPOINTS_LABEL} ({})", st.breakpoints);
        if item(ui, st.breakpoints > 0, &clear, None).clicked() {
            out.push(Command::Act(Action::ClearBreakpoints));
        }
        ui.separator();
        ui.menu_button("Speed", |ui| {
            for speed in SPEED_PRESETS {
                if ui.radio(st.speed == speed, speed_label(speed)).clicked() {
                    out.push(Command::SetSpeed(speed));
                }
            }
        });
    });
}

fn view_menu(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    ui.menu_button("View", |ui| {
        // The Run stage's dock groups (SS §5.6); a group shown again comes back in its place.
        for (group, label, shown) in m.workbench.view_toggles() {
            let mut on = shown;
            if ui.checkbox(&mut on, label).on_hover_text("Show or hide this part of the Run stage.").clicked() {
                out.push(Command::ToggleGroup(group));
            }
        }
        ui.menu_button("Go to panel", |ui| {
            for stage in Stage::ALL {
                ui.label(egui::RichText::new(stage.label()).weak());
                for tab in Tab::ALL.into_iter().filter(|t| t.stage() == stage) {
                    if ui.button(tab.menu_title()).on_hover_text(tab_description(tab)).clicked() {
                        out.push(Command::Act(Action::Focus(tab)));
                    }
                }
            }
        });
        ui.separator();
        if ui
            .button(STATISTICS_LABEL)
            .on_hover_text(
                "How many instructions ran and of which kinds (ALU, loads, stores, branches, ...), with \
                 percentages, plus the pipeline model's cycles per instruction.",
            )
            .clicked()
        {
            out.push(Command::Act(Action::ShowStatistics));
        }
        ui.separator();
        if ui.button("Reset layout").on_hover_text("Put every panel back where it started.").clicked() {
            out.push(Command::ResetLayout);
        }
        ui.separator();
        ui.menu_button("Theme", |ui| {
            for (theme, label) in THEME_ROWS {
                if ui.radio(m.settings.theme_choice() == theme, label).clicked() {
                    out.push(Command::SetTheme(theme));
                }
            }
        });
        if ui.button("Larger text").clicked() {
            out.push(Command::FontSize(FontChange::Larger));
        }
        if ui.button("Smaller text").clicked() {
            out.push(Command::FontSize(FontChange::Smaller));
        }
        if ui.button("Reset text size").clicked() {
            out.push(Command::FontSize(FontChange::Reset));
        }
    });
}

fn settings_menu(ui: &mut egui::Ui, m: &MenuCtx, out: &mut Vec<Command>) {
    let s = m.settings;
    ui.menu_button("Settings", |ui| {
        let toggles = [
            (SettingToggle::DelaySlots, s.machine.delay_slots, "Delay slots", "Simulate branch delay slots."),
            (
                SettingToggle::Pseudo,
                s.allow_pseudo,
                "Pseudo-instructions",
                "Allow pseudo-instructions (li, la, move, blt, …).",
            ),
            (
                SettingToggle::StartAtMain,
                s.machine.start_at_main,
                "Start at main",
                "Begin execution at the 'main' label.",
            ),
            (
                SettingToggle::AutoAssemble,
                s.auto_assemble,
                "Auto-assemble",
                "Assemble modified code before Run / Step.",
            ),
            (
                SettingToggle::SelfModifying,
                s.machine.self_modifying_code,
                "Self-modifying code",
                "Allow the program to store into its text segment.",
            ),
            (SettingToggle::RegNames, s.reg_names, "Register names", "Show $t0 instead of $8 in disassembly."),
            (
                SettingToggle::HighlightChanges,
                s.highlight_changes,
                "Highlight changes",
                "Highlight registers and memory changed by the last step or run.",
            ),
        ];
        for (toggle, value, label, tip) in toggles {
            let mut v = value;
            if ui.checkbox(&mut v, label).on_hover_text(tip).clicked() {
                out.push(Command::Toggle(toggle));
            }
        }
        ui.separator();
        if ui.button("All settings…").clicked() {
            out.push(Command::OpenWindow(ShellWindow::Settings(None)));
        }
    });
}

fn help_menu(ui: &mut egui::Ui, out: &mut Vec<Command>) {
    // Help ▸ Getting started and Help ▸ Reference open the Reference window in every stage (D10).
    let window = |target: Option<RefTarget>| Command::OpenWindow(ShellWindow::Reference(target));
    ui.menu_button("Help", |ui| {
        if ui.button("Getting started").on_hover_text("A beginner's guide to using the simulator.").clicked() {
            out.push(window(Some(RefTarget::Topic("getting-started".into()))));
        }
        if ui.button("MIPS reference").on_hover_text("Instructions, directives, syscalls and registers.").clicked() {
            out.push(window(None));
        }
        if ui.button("Syscall reference").clicked() {
            out.push(window(Some(RefTarget::Topic("syscalls-and-io".into()))));
        }
        ui.separator();
        if ui.button(WELCOME_TIPS_LABEL).clicked() {
            out.push(Command::OpenWindow(ShellWindow::Welcome));
        }
        if ui.button("Keyboard shortcuts").clicked() {
            out.push(Command::OpenWindow(ShellWindow::Shortcuts));
        }
        ui.separator();
        if ui.button("About").clicked() {
            out.push(Command::OpenWindow(ShellWindow::About));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(category: &'static str) -> Example {
        Example { title: "t", category, description: "d", file_name: "f.asm", source: "" }
    }

    #[test]
    fn categories_keep_first_appearance_order() {
        let list = [ex("Basics"), ex("Functions"), ex("Basics"), ex("Devices")];
        let groups = example_categories(&list);
        assert_eq!(groups, vec![("Basics", vec![0, 2]), ("Functions", vec![1]), ("Devices", vec![3])]);
        assert!(example_categories(&[]).is_empty());
        // The embedded examples are all reachable.
        let total: usize = example_categories(EXAMPLES).iter().map(|g| g.1.len()).sum();
        assert_eq!(total, EXAMPLES.len());
    }

    #[test]
    fn theme_rows_list_every_choice_once_in_menu_order() {
        let labels: Vec<&str> = THEME_ROWS.iter().map(|r| r.1).collect();
        assert_eq!(labels, ["Light", "Dark", "Follow system", "Phosphor"]);
        for (choice, _) in crate::settings_ui::THEMES {
            assert_eq!(THEME_ROWS.iter().filter(|r| r.0 == choice).count(), 1, "{choice:?}");
        }
    }

    /// D58: Cut and Copy need an editor selection, Paste is always available.
    #[test]
    fn edit_rows_follow_the_editor() {
        let idle = UiState::default();
        let enabled: Vec<EditorCommand> = edit_rows(&idle).into_iter().filter(|r| r.1).map(|r| r.0).collect();
        assert_eq!(
            enabled,
            [
                EditorCommand::Paste,
                EditorCommand::Find,
                EditorCommand::Replace,
                EditorCommand::GotoLine,
                EditorCommand::ToggleComment
            ]
        );
        let busy = UiState { edit_can_undo: true, edit_can_redo: true, edit_has_selection: true, ..idle };
        assert!(edit_rows(&busy).iter().all(|r| r.1));
        assert_eq!(edit_rows(&busy).len(), EditorCommand::ALL.len(), "Cut, Copy and Paste are in the menu");
    }

    #[test]
    fn run_again_once_finished() {
        let halted = UiState { loaded: true, halted: true, ..UiState::default() };
        assert_eq!(run_action(&halted), Action::RunAgain);
        assert_eq!(run_action(&UiState { halted: false, ..halted }), Action::Run);
    }

    #[test]
    fn every_tab_is_described() {
        for tab in Tab::ALL {
            assert!(tab_description(tab).ends_with('.'));
        }
    }
}
