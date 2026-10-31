//! The app menu under the header's logo and the Export menu (SS §7, WN §2,
//! WN §14.1; boards `5-windows/WbWindow.png` and `WinExportMenu.png`).
//!
//! The app menu is one panel with five columns, FILE · EDIT · RUN · VIEW ·
//! HELP (widths 1.5 : 1 : 1 : 1 : 1), holding every command and its shortcut.
//! Items that do not apply right now are greyed, not hidden, and say why on
//! hover, so students learn where things live. What the menu holds is a model
//! ([`app_menu_model`], [`submenu_rows`]); [`app_menu`] and [`export_menu`]
//! draw it with the `wb::menu` rows. Keyboard: Up/Down move within a column,
//! Left/Right between columns (Right enters a submenu), Enter activates, Esc
//! closes ([`nav`]).

pub mod nav;

use crate::appearance::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::commands::{Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::examples::{EXAMPLES, Example};
use crate::export::ExportKind;
use crate::files::display_name;
use crate::header::APP_BRAND;
use crate::panels::{Action, RefTarget, Tab};
use crate::settings::{Settings, SettingsPage, ThemeChoice};
use crate::shortcuts;
use crate::theme::palette;
use crate::wb::TypeRole;
use crate::wb::menu::{self as wbmenu, MenuItem};
use crate::wb::metrics::{metrics, text_w};
use crate::workbench::{Stage, Workbench};
use eframe::egui::containers::menu::{MenuState, SubMenu};
use eframe::egui::{
    self, Align, Context, Key, KeyboardShortcut, Layout, Margin, Modifiers, Popup, PopupCloseBehavior, Rect, Response,
    Stroke, Ui, UiBuilder, pos2,
};
use nav::Nav;

/// Menu item labels that other parts of the UI refer to by name (tooltips
/// such as "Run › Clear all breakpoints removes them"), so they never drift apart.
pub const CLEAR_BREAKPOINTS_LABEL: &str = "Clear all breakpoints";
/// Help › Welcome tips.
pub const WELCOME_TIPS_LABEL: &str = "Welcome tips";
/// Run › Breakpoints….
pub const BREAKPOINTS_LABEL: &str = "Breakpoints…";
/// View › Statistics….
pub const STATISTICS_LABEL: &str = "Statistics…";
/// Run › Back (F8).
pub const BACK_LABEL: &str = "Back";
/// Run › Step over (F10).
pub const STEP_OVER_LABEL: &str = "Step over";
/// Run › Step out (F11).
pub const STEP_OUT_LABEL: &str = "Step out";

/// The app menu's column titles, left to right.
pub const COLUMN_TITLES: [&str; 5] = ["FILE", "EDIT", "RUN", "VIEW", "HELP"];
/// The columns' relative widths (WN §2).
const COLUMN_WEIGHTS: [f32; 5] = [1.5, 1.0, 1.0, 1.0, 1.0];
/// The app menu's width on the board (px), and how far it stays from the window's right edge.
const MENU_W: f32 = 1180.0;
const MENU_EDGE: f32 = 24.0;
/// The gap between the logo and the menus (px).
const MENU_GAP: f32 = 4.0;
/// Each column's top and bottom padding (px).
const COLUMN_PAD_Y: f32 = 10.0;
/// Recent files shown inline in FILE; the rest go into More….
pub const RECENT_INLINE: usize = 5;
/// Minimum widths of the submenus and of the Export menu (board px).
const SUBMENU_MIN_W: f32 = 220.0;
const EXPORT_MENU_MIN_W: f32 = 300.0;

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
        // R39: the stack view moved to the Stack tab.
        Tab::Memory => "Memory contents as words or bytes, in hex, decimal, binary, float or characters.",
        Tab::Console => "The program's input and output (syscalls).",
        Tab::Messages => "Assembler errors and warnings, and messages from running the program.",
        Tab::Symbols => {
            "Every label in the program and its address, with each data variable's type and initial value as assembled."
        }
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

// ---------------------------------------------------------------------------
// The model

/// What a menu row does.
#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// A group title inside a submenu ("WRITE", "ASSEMBLE", "RUN" in Go to panel).
    Title,
    /// A header for the sub-rows below it (Open Recent, Export, Theme): not clickable.
    Header,
    /// Clicking (or Enter) gives this command and closes the menu.
    Command(Command),
    /// Hovering (or Enter, or Right) opens this submenu.
    Submenu(Submenu),
}

/// The app menu's submenus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submenu {
    /// FILE ▸ Examples: the categories.
    Examples,
    /// One category of examples (index into [`example_categories`]).
    Category(usize),
    /// FILE ▸ More…: the recent files past the first [`RECENT_INLINE`].
    MoreRecent,
    /// VIEW ▸ Go to panel: every tab, by stage.
    GoToPanel,
}

/// One row of a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuRow {
    pub label: String,
    /// Shortcut text, right-aligned (display only).
    pub key: Option<String>,
    /// A ✓ (true) or ☐ (false) in the check column.
    pub check: Option<bool>,
    /// Greyed (not hidden) when false.
    pub enabled: bool,
    /// An indented sub-row (24 px).
    pub sub: bool,
    /// A painted ▸ at the right (submenus and the inline groups' headers).
    pub caret: bool,
    /// A 1 px rule on the row's top edge (the row starts a group).
    pub rule_above: bool,
    pub tooltip: Option<String>,
    /// Why the row is greyed.
    pub disabled_tooltip: Option<String>,
    pub kind: RowKind,
}

impl MenuRow {
    fn new(label: impl Into<String>, kind: RowKind) -> Self {
        Self {
            label: label.into(),
            key: None,
            check: None,
            enabled: true,
            sub: false,
            caret: matches!(kind, RowKind::Submenu(_)),
            rule_above: false,
            tooltip: None,
            disabled_tooltip: None,
            kind,
        }
    }

    fn cmd(label: impl Into<String>, cmd: Command) -> Self {
        Self::new(label, RowKind::Command(cmd))
    }

    fn act(label: impl Into<String>, action: Action) -> Self {
        Self::cmd(label, Command::Act(action))
    }

    fn key(self, key: String) -> Self {
        Self { key: Some(key), ..self }
    }

    fn check(self, on: bool) -> Self {
        Self { check: Some(on), ..self }
    }

    /// Enabled when `on`; otherwise greyed, saying `why` on hover.
    fn when(self, on: bool, why: impl Into<String>) -> Self {
        Self { enabled: on, disabled_tooltip: (!on).then(|| why.into()), ..self }
    }

    fn sub(self) -> Self {
        Self { sub: true, ..self }
    }

    fn caret(self) -> Self {
        Self { caret: true, ..self }
    }

    fn rule(self) -> Self {
        Self { rule_above: true, ..self }
    }

    fn tip(self, tip: impl Into<String>) -> Self {
        Self { tooltip: Some(tip.into()), ..self }
    }

    /// The command a click gives, if the row gives one.
    #[cfg(test)]
    pub fn command(&self) -> Option<&Command> {
        match &self.kind {
            RowKind::Command(cmd) => Some(cmd),
            _ => None,
        }
    }

    /// Keyboard navigation stops on this row (enabled commands and submenus).
    pub fn navigable(&self) -> bool {
        self.enabled && matches!(self.kind, RowKind::Command(_) | RowKind::Submenu(_))
    }
}

/// One column of the app menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuColumn {
    pub title: &'static str,
    pub rows: Vec<MenuRow>,
}

/// The shortcut text of File ▸ Exit (display only: the OS sends the close request).
fn exit_key(ctx: &Context) -> String {
    let exit = if ctx.os().is_mac() {
        KeyboardShortcut::new(Modifiers::COMMAND, Key::Q)
    } else {
        KeyboardShortcut::new(Modifiers::ALT, Key::F4)
    };
    shortcuts::text(ctx, &exit)
}

/// Why exports are greyed (WN §14.1, verbatim).
pub const EXPORT_NEEDS_SOURCE: &str = "Write a program first.";
pub const EXPORT_NEEDS_STATE: &str = "Assemble the program (F3) first; this exports its current state.";

/// The seven export rows in [`ExportKind::MENU_GROUPS`] order, with a rule
/// above each group but the first (WN §14.1).
pub fn export_rows(state: &UiState) -> Vec<MenuRow> {
    let mut rows = Vec::new();
    for (g, group) in ExportKind::MENU_GROUPS.iter().enumerate() {
        for (i, &kind) in group.iter().enumerate() {
            let (enabled, why) = if kind.uses_machine_state() {
                (state.can_export_state(), EXPORT_NEEDS_STATE)
            } else {
                (state.can_export(), EXPORT_NEEDS_SOURCE)
            };
            // An empty editor greys everything with the same reason.
            let why = if state.can_export() { why } else { EXPORT_NEEDS_SOURCE };
            let mut row = MenuRow::cmd(kind.menu_label(), Command::Export(kind)).tip(kind.tooltip()).when(enabled, why);
            row.rule_above = g > 0 && i == 0;
            rows.push(row);
        }
    }
    rows
}

fn file_column(ctx: &Context, cx: &MenuCtx) -> MenuColumn {
    let key = |sc: KeyboardShortcut| shortcuts::text(ctx, &sc);
    let mut rows = vec![
        MenuRow::act("New", Action::NewFile).key(key(shortcuts::NEW)).tip("Start a new program from a template."),
        MenuRow::act("Open…", Action::OpenFile).key(key(shortcuts::OPEN)).tip("Open an assembly file."),
        MenuRow::new("Open Recent", RowKind::Header).caret(),
    ];
    let recent = &cx.settings.recent_files;
    if recent.is_empty() {
        rows.push(
            MenuRow::new("No recent files", RowKind::Header).sub().when(false, "Files you open or save appear here."),
        );
    }
    for path in recent.iter().take(RECENT_INLINE) {
        rows.push(recent_row(path).sub());
    }
    if recent.len() > RECENT_INLINE {
        rows.push(MenuRow::new("More…", RowKind::Submenu(Submenu::MoreRecent)).sub().tip("The older recent files."));
    }
    if !recent.is_empty() {
        rows.push(MenuRow::cmd("Clear recent files", Command::ClearRecent).sub().tip("Forget the recent files list."));
    }
    rows.push(
        MenuRow::new("Examples", RowKind::Submenu(Submenu::Examples))
            .tip("Example programs to open and learn from, by topic."),
    );
    rows.push(MenuRow::act("Save", Action::Save).key(key(shortcuts::SAVE)).rule().tip("Save the program."));
    rows.push(
        MenuRow::act("Save As…", Action::SaveAs).key(key(shortcuts::SAVE_AS)).tip("Save the program under a new name."),
    );
    rows.push(MenuRow::new("Export", RowKind::Header).caret().rule());
    rows.extend(export_rows(cx.state).into_iter().map(MenuRow::sub));
    rows.push(MenuRow::cmd("Exit", Command::Exit).key(exit_key(ctx)).rule().tip("Close the simulator."));
    MenuColumn { title: COLUMN_TITLES[0], rows }
}

/// A recent file: its name, the full path on hover; greyed when it is gone.
fn recent_row(path: &std::path::Path) -> MenuRow {
    let exists = path.exists();
    MenuRow::act(display_name(path), Action::OpenPath(path.to_path_buf()))
        .tip(path.display().to_string())
        .when(exists, format!("{} (not found)", path.display()))
}

fn edit_column(ctx: &Context, cx: &MenuCtx) -> MenuColumn {
    let rows = edit_rows(cx.state)
        .into_iter()
        .map(|(cmd, enabled)| {
            let why = match cmd {
                EditorCommand::Undo => "Nothing to undo in the editor.",
                EditorCommand::Redo => "Nothing to redo in the editor.",
                _ => "Select some text in the editor first.",
            };
            let row = MenuRow::cmd(cmd.label(), Command::Editor(cmd))
                .key(shortcuts::text(ctx, &cmd.shortcut()))
                .tip(cmd.tooltip())
                .when(enabled, why);
            if matches!(cmd, EditorCommand::Cut | EditorCommand::Find) { row.rule() } else { row }
        })
        .collect();
    MenuColumn { title: COLUMN_TITLES[1], rows }
}

fn run_column(ctx: &Context, cx: &MenuCtx) -> MenuColumn {
    let st = cx.state;
    let key = |sc: KeyboardShortcut| shortcuts::text(ctx, &sc);
    let to_cursor = st.can_run() && !st.halted && st.cursor_known;
    let to_cursor_why = if !st.cursor_known {
        "Click on a line in the editor first."
    } else if st.halted {
        "The program has finished. Press Reset (F12) first."
    } else {
        st.run_disabled_reason()
    };
    let rows = vec![
        MenuRow::act("Assemble", Action::Assemble)
            .key(key(shortcuts::ASSEMBLE))
            .tip("Assemble the program in the editor."),
        MenuRow::act(st.run_label(), run_action(st))
            .key(key(shortcuts::RUN))
            .tip("Run, or continue after a pause or breakpoint; once finished, run it again.")
            .when(st.can_run(), st.run_disabled_reason()),
        MenuRow::act("Pause", Action::Pause)
            .key(key(shortcuts::PAUSE))
            .tip("Pause the running program.")
            .when(st.can_pause(), "The program is not running."),
        MenuRow::act("Step", Action::Step)
            .key(key(shortcuts::STEP))
            .tip("Execute one instruction.")
            .when(st.can_step(), st.step_disabled_reason()),
        MenuRow::act(BACK_LABEL, Action::StepBack)
            .key(key(shortcuts::STEP_BACK))
            .tip("Undo the last instruction, restoring registers, memory and output.")
            .when(st.can_step_back(), st.step_back_disabled_reason()),
        MenuRow::act(STEP_OVER_LABEL, Action::StepOver)
            .key(key(shortcuts::STEP_OVER))
            .tip(
                "Execute one instruction, but run a call (jal, jalr, bal, bgezal, bltzal) all the way until it \
                 returns, stopping at the instruction after it. Breakpoints inside the call still stop it.",
            )
            .when(st.can_step_over(), st.step_disabled_reason()),
        MenuRow::act(STEP_OUT_LABEL, Action::StepOut)
            .key(key(shortcuts::STEP_OUT))
            .tip(
                "Run until the function executing now returns (its jr $ra), stopping in the caller just after \
                 the call. Breakpoints still stop it.",
            )
            .when(st.can_step_over(), st.step_disabled_reason()),
        MenuRow::act("Reset", Action::Reset)
            .key(key(shortcuts::RESET))
            .tip("Reset the program to its starting state.")
            .when(st.can_reset(), "No program is loaded. Assemble one first (F3)."),
        MenuRow::cmd("Run to cursor", Command::RunToCursor)
            .rule()
            .tip("Run until execution reaches the line with the editor's text cursor.")
            .when(to_cursor, to_cursor_why),
        MenuRow::cmd("Toggle breakpoint", Command::ToggleBreakpointHere).key(key(shortcuts::TOGGLE_BREAKPOINT)).tip(
            "Toggle a breakpoint on the line with the editor's text cursor (when the Editor tab is showing), on \
             the selected row (when the Text Segment tab is showing), otherwise on the current instruction (the \
             PC).",
        ),
        MenuRow::act(BREAKPOINTS_LABEL, Action::ShowBreakpoints)
            .tip("List every breakpoint with its address, label and source line; go to or remove them."),
        MenuRow::act(CLEAR_BREAKPOINTS_LABEL, Action::ClearBreakpoints)
            .tip("Remove every breakpoint (you can undo it).")
            .when(cx.breakpoints > 0, "No breakpoints are set."),
        MenuRow::cmd(
            "Program arguments…",
            Command::OpenWindow(ShellWindow::Settings(Some(SettingsPage::ProgramArguments))),
        )
        .rule()
        .tip("The arguments the program receives in $a0 and $a1 (a page of the Settings window)."),
        MenuRow::cmd("Branch delay slots", Command::Toggle(SettingToggle::DelaySlots))
            .check(cx.settings.machine.delay_slots)
            .tip("Simulate branch delay slots: the instruction after a branch or jump always runs."),
    ];
    MenuColumn { title: COLUMN_TITLES[2], rows }
}

fn view_column(cx: &MenuCtx) -> MenuColumn {
    let s = cx.settings;
    let mut rows: Vec<MenuRow> = cx
        .workbench
        .view_toggles()
        .into_iter()
        .map(|(group, label, shown)| {
            MenuRow::cmd(label, Command::ToggleGroup(group))
                .check(shown)
                .tip("Show or hide this part of the Run stage.")
        })
        .collect();
    rows.push(MenuRow::new("Go to panel", RowKind::Submenu(Submenu::GoToPanel)).tip("Show any panel, in its stage."));
    rows.push(MenuRow::act(STATISTICS_LABEL, Action::ShowStatistics).rule().tip(
        "How many instructions ran and of which kinds (ALU, loads, stores, branches, ...), with percentages, plus \
         the pipeline model's cycles per instruction.",
    ));
    rows.push(MenuRow::cmd("Reset layout", Command::ResetLayout).tip("Put every panel back where it started."));
    let larger = s.font_size < MAX_FONT_SIZE || s.code_font_size < MAX_FONT_SIZE;
    let smaller = s.font_size > MIN_FONT_SIZE || s.code_font_size > MIN_FONT_SIZE;
    let default = s.font_size == DEFAULT_FONT_SIZE && s.code_font_size == DEFAULT_FONT_SIZE;
    rows.push(
        MenuRow::cmd("Larger text", Command::FontSize(FontChange::Larger))
            .rule()
            .when(larger, "The text is at its largest size."),
    );
    rows.push(
        MenuRow::cmd("Smaller text", Command::FontSize(FontChange::Smaller))
            .when(smaller, "The text is at its smallest size."),
    );
    rows.push(
        MenuRow::cmd("Reset text size", Command::FontSize(FontChange::Reset))
            .when(!default, "The text is at its default size."),
    );
    rows.push(MenuRow::new("Theme", RowKind::Header).caret().rule());
    let current = s.theme_choice();
    for (theme, label) in THEME_ROWS {
        let mut row = MenuRow::cmd(label, Command::SetTheme(theme)).sub();
        if theme == current {
            row = row.check(true);
        }
        rows.push(row);
    }
    rows.push(
        MenuRow::cmd("Settings…", Command::OpenWindow(ShellWindow::Settings(None)))
            .rule()
            .tip("Every setting: machine, program arguments, assembler, editor and display."),
    );
    MenuColumn { title: COLUMN_TITLES[3], rows }
}

fn help_column() -> MenuColumn {
    // Help ▸ Getting started and Help ▸ Reference open the Reference window in every stage (D10).
    let window = |target: Option<RefTarget>| Command::OpenWindow(ShellWindow::Reference(target));
    let rows = vec![
        MenuRow::cmd("Getting started", window(Some(RefTarget::Topic("getting-started".into()))))
            .tip("A beginner's guide to using the simulator."),
        MenuRow::cmd("Reference", window(None)).tip("Instructions, directives, syscalls and registers."),
        MenuRow::cmd("Keyboard shortcuts", Command::OpenWindow(ShellWindow::Shortcuts))
            .tip("Every keyboard shortcut on one page."),
        MenuRow::cmd(WELCOME_TIPS_LABEL, Command::OpenWindow(ShellWindow::Welcome))
            .tip("The welcome window with its tips."),
        MenuRow::cmd(format!("About {APP_BRAND}"), Command::OpenWindow(ShellWindow::About)).rule(),
    ];
    MenuColumn { title: COLUMN_TITLES[4], rows }
}

/// Everything the app menu holds, column by column (SS §7.2, WN §2, D9).
pub fn app_menu_model(ctx: &Context, cx: &MenuCtx) -> [MenuColumn; 5] {
    [file_column(ctx, cx), edit_column(ctx, cx), run_column(ctx, cx), view_column(cx), help_column()]
}

/// The rows of a submenu.
pub fn submenu_rows(kind: Submenu, cx: &MenuCtx) -> Vec<MenuRow> {
    match kind {
        Submenu::Examples => example_categories(EXAMPLES)
            .into_iter()
            .enumerate()
            .map(|(i, (category, _))| MenuRow::new(category, RowKind::Submenu(Submenu::Category(i))))
            .collect(),
        Submenu::Category(i) => example_categories(EXAMPLES)
            .get(i)
            .map(|(_, indices)| {
                indices
                    .iter()
                    .map(|&e| MenuRow::act(EXAMPLES[e].title, Action::OpenExample(e)).tip(EXAMPLES[e].description))
                    .collect()
            })
            .unwrap_or_default(),
        Submenu::MoreRecent => cx.settings.recent_files.iter().skip(RECENT_INLINE).map(|p| recent_row(p)).collect(),
        Submenu::GoToPanel => {
            let mut rows = Vec::new();
            for stage in Stage::ALL {
                rows.push(MenuRow::new(stage.label().to_uppercase(), RowKind::Title));
                for tab in Tab::ALL.into_iter().filter(|t| t.stage() == stage) {
                    rows.push(MenuRow::act(tab.menu_title(), Action::Focus(tab)).tip(tab_description(tab)));
                }
            }
            rows
        }
    }
}

// ---------------------------------------------------------------------------
// Drawing

/// The app menu's outer width: the board's 1180 px (text-scaled, PLAN §0
/// rule 7), but never wider than the window less 24 px, so that it ends 12 px
/// from the right edge as it starts 12 px from the left.
pub fn app_menu_width(ui: &Ui) -> f32 {
    let screen = ui.ctx().content_rect().width();
    text_w(ui, MENU_W, false).min(screen - MENU_EDGE).max(1.0)
}

/// The app menu, opened by the header's logo: an `egui::Popup::menu` from the
/// logo's response, 4 px below it, with the five columns.
pub fn app_menu(ui: &mut Ui, logo: &Response, cx: &MenuCtx, out: &mut Vec<Command>) {
    let p = palette(ui);
    // The columns' width: the frame's stroke is inside the menu's outer width.
    let width = app_menu_width(ui) - 2.0 * p.frame.width;
    let frame = wbmenu::menu_frame(&p).inner_margin(Margin::ZERO);
    let screen = ui.ctx().content_rect();
    // Taller than the window (many recent files at 600 px): the columns scroll.
    let max_h = (screen.bottom() - logo.rect.bottom() - MENU_GAP - 2.0 * p.frame.width - 8.0).max(120.0);
    let state = logo.id.with("mips-app-menu");
    // A stage switch closes the menu (SS §7.1): remember the stage it opened in.
    let opened_in = state.with("stage");
    if logo.clicked() {
        ui.data_mut(|d| d.insert_temp(opened_in, cx.state.stage));
    }
    Popup::menu(logo)
        .gap(MENU_GAP)
        .width(width)
        .frame(frame)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if ui.data(|d| d.get_temp::<Stage>(opened_in)).is_some_and(|stage| stage != cx.state.stage) {
                ui.close();
            }
            ui.set_width(width);
            // The popup's first (sizing) pass offers only egui's default area height.
            ui.set_max_height(max_h);
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            let mut nav = Nav::begin(ui, state);
            let model = app_menu_model(ui.ctx(), cx);
            egui::ScrollArea::vertical()
                .id_salt("mips-app-menu-scroll")
                .max_height(max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| columns(ui, width, &model, cx, &mut nav, out));
            nav.end(ui);
        });
}

/// The columns' widths in `width`: shares in the ratio 1.5 : 1 : 1 : 1 : 1
/// (WN §2), but never narrower than a column's widest row (`natural`) while
/// the menu has room for every row. When it has not (a narrow window), each
/// column gets its natural width scaled down alike, and long labels are cut
/// with "…" (their full text is the tooltip).
#[cfg(test)]
pub fn column_widths(width: f32, natural: [f32; 5]) -> [f32; 5] {
    let w = stack_widths(width, &natural, &COLUMN_WEIGHTS);
    std::array::from_fn(|i| w[i])
}

/// [`column_widths`] for any number of columns with their own `weights`.
pub fn stack_widths(width: f32, natural: &[f32], weights: &[f32]) -> Vec<f32> {
    let n = natural.len();
    let need: f32 = natural.iter().sum();
    if need >= width {
        return natural.iter().map(|w| w * width / need).collect();
    }
    let mut fixed = vec![false; n];
    loop {
        let rest = width - (0..n).filter(|&i| fixed[i]).map(|i| natural[i]).sum::<f32>();
        let total: f32 = (0..n).filter(|&i| !fixed[i]).map(|i| weights[i]).sum();
        let share = |i: usize| if total > 0.0 { rest * weights[i] / total } else { 0.0 };
        let grow: Vec<usize> = (0..n).filter(|&i| !fixed[i] && natural[i] > share(i)).collect();
        if grow.is_empty() {
            return (0..n).map(|i| if fixed[i] { natural[i] } else { share(i) }).collect();
        }
        for i in grow {
            fixed[i] = true;
        }
    }
}

/// How the five columns are arranged, from the fullest: side by side; HELP
/// under EDIT; HELP under FILE and VIEW under EDIT (R59). Each inner list is
/// one stack of columns, top to bottom.
const ARRANGEMENTS: [&[&[usize]]; 3] =
    [&[&[0], &[1], &[2], &[3], &[4]], &[&[0], &[1, 4], &[2], &[3]], &[&[0, 4], &[1, 3], &[2]]];

/// The arrangement of the columns in `width` (R59): the first of
/// [`ARRANGEMENTS`] whose stacks fit their widest rows side by side, so a
/// narrow window wraps the menu into fewer, taller columns (it scrolls when
/// taller than the window) instead of cutting labels with "…". Only when
/// even three stacks do not fit are labels cut.
pub fn arrangement(width: f32, natural: [f32; 5]) -> Vec<Vec<usize>> {
    let need =
        |stacks: &[&[usize]]| -> f32 { stacks.iter().map(|s| s.iter().map(|&i| natural[i]).fold(0.0, f32::max)).sum() };
    let pick = ARRANGEMENTS.iter().find(|a| need(a) <= width + 0.5).unwrap_or(&ARRANGEMENTS[ARRANGEMENTS.len() - 1]);
    pick.iter().map(|s| s.to_vec()).collect()
}

/// The width a row needs to show its label and key uncut (mirrors the
/// `wb::menu` row geometry: padding 14 / 36, check column 14, gap 8, key gap
/// 24, caret 14, padding 14, × chrome scale).
fn natural_width(ui: &Ui, row: &MenuRow) -> f32 {
    let s = metrics(ui).s;
    let measure = |role, t: &str| {
        crate::wb::text::glyph_text(ui, role, t, egui::Color32::PLACEHOLDER, egui::text::TextWrapping::no_max_width())
            .size()
            .x
    };
    if row.kind == RowKind::Title {
        return measure(TypeRole::MenuGroup, &row.label) + 28.0 * s;
    }
    let role = if row.sub { TypeRole::MenuSubItem } else { TypeRole::MenuItem };
    let pad_left = if row.sub { 36.0 } else { 14.0 };
    let mut w = (pad_left + 14.0 + 8.0 + 14.0) * s + measure(role, &row.label);
    if let Some(key) = &row.key {
        w += 24.0 * s + measure(TypeRole::MenuKey, key);
    }
    if row.caret {
        w += 14.0 * s;
    }
    w
}

/// The width each column needs to show every row uncut (its title included).
pub fn natural_widths(ui: &Ui, model: &[MenuColumn; 5]) -> [f32; 5] {
    std::array::from_fn(|i| {
        let title = MenuRow::new(model[i].title, RowKind::Title);
        model[i].rows.iter().chain([&title]).map(|r| natural_width(ui, r)).fold(0.0, f32::max).ceil()
    })
}

/// The columns side by side, with the 1 px rules between them; in a narrow
/// window some are stacked under others ([`arrangement`]), with a rule
/// between the stacked columns.
fn columns(ui: &mut Ui, width: f32, model: &[MenuColumn; 5], cx: &MenuCtx, nav: &mut Nav, out: &mut Vec<Command>) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let top = ui.cursor().min;
    let natural = natural_widths(ui, model);
    let stacks = arrangement(width, natural);
    let stack_natural: Vec<f32> = stacks.iter().map(|st| st.iter().map(|&i| natural[i]).fold(0.0, f32::max)).collect();
    let weights: Vec<f32> = stacks.iter().map(|st| st.iter().map(|&i| COLUMN_WEIGHTS[i]).fold(0.0, f32::max)).collect();
    let widths = stack_widths(width, &stack_natural, &weights);
    let mut x = top.x;
    let mut bottom = top.y;
    let mut rules = Vec::new();
    for (k, stack) in stacks.iter().enumerate() {
        let right = if k + 1 == stacks.len() { top.x + width } else { (x + widths[k]).round() };
        let rect = Rect::from_min_max(pos2(x, top.y), pos2(right, top.y + 100_000.0));
        let mut col = ui.new_child(
            UiBuilder::new().id_salt(("mips-app-menu-column", k)).max_rect(rect).layout(Layout::top_down(Align::Min)),
        );
        col.spacing_mut().item_spacing = egui::Vec2::ZERO;
        col.set_width(rect.width());
        // One keyboard column per visual column: Up/Down runs through the
        // stacked columns, Left/Right moves to the column beside it.
        nav.column();
        for (j, &i) in stack.iter().enumerate() {
            if j > 0 {
                wbmenu::rule(&mut col);
            }
            col.add_space(COLUMN_PAD_Y * s);
            wbmenu::group_title(&mut col, model[i].title);
            draw_rows(&mut col, &model[i].rows, cx, nav, out);
            col.add_space(COLUMN_PAD_Y * s);
        }
        bottom = bottom.max(col.min_rect().bottom());
        if k + 1 < stacks.len() {
            rules.push(right - 0.5);
        }
        x = right;
    }
    let used = Rect::from_min_max(top, pos2(top.x + width, bottom));
    for x in rules {
        ui.painter().vline(x, used.y_range(), Stroke::new(1.0, p.cell_border));
    }
    ui.advance_cursor_after_rect(used);
}

/// Draw menu rows; a click on a command row gives its command and closes the menu.
fn draw_rows(ui: &mut Ui, rows: &[MenuRow], cx: &MenuCtx, nav: &mut Nav, out: &mut Vec<Command>) {
    for row in rows {
        if row.kind == RowKind::Title {
            wbmenu::group_title(ui, &row.label);
            continue;
        }
        let mut item =
            MenuItem::new(&row.label).enabled(row.enabled).sub(row.sub).submenu(row.caret).rule_above(row.rule_above);
        if let Some(key) = &row.key {
            item = item.key(key);
        }
        if let Some(on) = row.check {
            item = item.check(on);
        }
        if let Some(tip) = &row.tooltip {
            item = item.tooltip(tip);
        }
        if let Some(tip) = &row.disabled_tooltip {
            item = item.disabled_tooltip(tip);
        }
        if matches!(row.kind, RowKind::Submenu(_)) && row.enabled {
            // A row whose submenu is open stays hot while the pointer is in the submenu.
            let id = SubMenu::id_from_widget_id(ui.next_auto_id());
            item = item.hot(MenuState::from_ui(ui, |state, _| state.open_item == Some(id)));
        }
        let response = wbmenu::item(ui, item);
        record_row(ui, &row.label, response.rect);
        if row.navigable() {
            nav.push(ui, &response, matches!(row.kind, RowKind::Submenu(_)));
        }
        match &row.kind {
            RowKind::Command(cmd) if response.clicked() && row.enabled => {
                out.push(cmd.clone());
                ui.close();
            }
            RowKind::Submenu(kind) if row.enabled => {
                let rows = submenu_rows(*kind, cx);
                submenu(ui, &response, nav, |ui, nav| draw_rows(ui, &rows, cx, nav, out));
            }
            _ => {}
        }
    }
}

/// A submenu of the row `parent`, in the kit's menu frame.
fn submenu(ui: &mut Ui, parent: &Response, nav: &mut Nav, add: impl FnOnce(&mut Ui, &mut Nav)) {
    ui.scope(|ui| {
        // `SubMenu` frames itself from the style: the menu frame's margin.
        ui.spacing_mut().menu_margin = Margin::symmetric(0, 4);
        SubMenu::new().show(ui, parent, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.set_min_width(text_w(ui, SUBMENU_MIN_W, false));
            nav.submenu(ui, parent.id, |ui, nav| add(ui, nav));
        });
    });
}

/// The Export menu, opened by the Assemble header's "Export dump…": the seven
/// export rows with the File ▸ Export rules (WN §14.1).
pub fn export_menu(ui: &mut Ui, anchor: &Response, cx: &MenuCtx, out: &mut Vec<Command>) {
    let p = palette(ui);
    let state = anchor.id.with("mips-export-menu");
    Popup::menu(anchor)
        .gap(MENU_GAP)
        .frame(wbmenu::menu_frame(&p))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            ui.set_min_width(text_w(ui, EXPORT_MENU_MIN_W, false));
            let mut nav = Nav::begin(ui, state);
            nav.column();
            draw_rows(ui, &export_rows(cx.state), cx, &mut nav, out);
            nav.end(ui);
        });
}

// Where the last frame drew each row, for the shots (they hover rows by label).
#[cfg(test)]
thread_local! {
    static ROW_RECTS: std::cell::RefCell<std::collections::HashMap<String, Rect>> = Default::default();
}

#[cfg(test)]
fn record_row(ui: &Ui, label: &str, rect: Rect) {
    if !ui.is_sizing_pass() {
        ROW_RECTS.with(|m| m.borrow_mut().insert(label.to_owned(), rect));
    }
}

#[cfg(not(test))]
fn record_row(_: &Ui, _: &str, _: Rect) {}

/// Where the row labelled `label` was drawn last (tests and shots).
#[cfg(test)]
pub fn row_rect(label: &str) -> Option<Rect> {
    ROW_RECTS.with(|m| m.borrow().get(label).copied())
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
