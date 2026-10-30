//! Dockable panels and the context they share.
//!
//! Every panel is a struct with `new()` and
//! `ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx)`, plus the dock hooks
//! `badge(&self, cx)` and `tab_bar_accessory(&mut self, ui, cx)` (PLAN §3 C18).
//! Panels read and mutate the machine/document directly for local concerns
//! (e.g. editing a register while paused) and push an [`Action`] for anything
//! the app shell must coordinate (assembling, running, file dialogs, focusing
//! another tab).

pub mod bitmap;
pub mod code_view;
pub mod console;
pub mod devices;
pub mod editor;
pub mod encoding;
pub mod example_list;
pub mod inspector;
pub mod keyboard;
pub mod layout_map;
pub mod live;
pub mod log;
pub mod machine;
pub mod memory;
pub mod messages;
pub mod outline;
pub mod pipeline;
pub mod problems;
pub mod reference;
pub mod registers;
pub mod report;
pub mod stack;
pub mod symbols;
#[cfg(test)]
pub mod testing;
pub mod text_segment;
pub mod variables;

pub use self::log::*;

use crate::breakpoint_list::BreakpointBook;
use crate::commands::UiState;
use crate::document::Document;
use crate::export::ExportKind;
use crate::run_state::RunView;
use crate::settings::{Settings, SettingsFocus};
use crate::status_bar::NoteKind;
use crate::workbench::{DockGroup, LayoutMode, Stage};
use eframe::egui::{RichText, Ui};
use mips_core::cpu::CpuState;
use mips_core::isa::Op;
use mips_core::{Machine, SourceLoc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

/// Every dockable tab. Append-only: the serde names are stored in layouts and
/// frozen by `tab_serde_names_are_stable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    /// Source code editor.
    Editor,
    /// The Listing: assembled text segment with breakpoints, addresses, machine code, basic & source.
    TextSegment,
    /// Breakdown of the selected / current instruction (fields, binary, meaning).
    Inspector,
    /// The general-purpose registers.
    Registers,
    /// Memory hex viewer.
    Memory,
    /// Program console I/O.
    Console,
    /// Assembler and runtime messages.
    Messages,
    /// Labels and data variables of the build.
    Symbols,
    /// Built-in MIPS reference.
    Reference,
    /// 5-stage pipeline diagram.
    Pipeline,
    /// Bitmap display (memory-mapped pixels).
    Bitmap,
    /// Keyboard & display MMIO simulator.
    Keyboard,
    /// The program's sections and labels.
    Outline,
    /// Errors, warnings and lints while writing.
    Problems,
    /// The bundled example programs.
    Examples,
    /// The build report.
    Report,
    /// Where the program sits in memory.
    MemoryLayout,
    /// How the selected listing row is encoded.
    Encoding,
    /// The Run stage's code view.
    Code,
    /// The data path of the instruction at the PC.
    Machine,
    /// Bitmap and keyboard devices side by side.
    Devices,
    /// The floating-point registers.
    Fpu,
    /// The coprocessor 0 registers.
    Cp0,
    /// Call frames and the words of the stack.
    Stack,
    /// The program's variables with live values.
    Variables,
}

impl Tab {
    pub const ALL: [Tab; 25] = [
        Tab::Editor,
        Tab::TextSegment,
        Tab::Inspector,
        Tab::Registers,
        Tab::Memory,
        Tab::Console,
        Tab::Messages,
        Tab::Symbols,
        Tab::Reference,
        Tab::Pipeline,
        Tab::Bitmap,
        Tab::Keyboard,
        Tab::Outline,
        Tab::Problems,
        Tab::Examples,
        Tab::Report,
        Tab::MemoryLayout,
        Tab::Encoding,
        Tab::Code,
        Tab::Machine,
        Tab::Devices,
        Tab::Fpu,
        Tab::Cp0,
        Tab::Stack,
        Tab::Variables,
    ];

    /// The dock title.
    pub fn title(self) -> &'static str {
        match self {
            Tab::Editor => "Editor",
            Tab::TextSegment => "Listing",
            Tab::Inspector => "Inspector",
            Tab::Registers => "Registers",
            Tab::Memory => "Memory",
            Tab::Console => "Console",
            Tab::Messages => "Messages",
            Tab::Symbols => "Labels & Variables",
            Tab::Reference => "Reference",
            Tab::Pipeline => "Pipeline",
            Tab::Bitmap => "Bitmap Display",
            Tab::Keyboard => "Keyboard & Display",
            Tab::Outline => "Outline",
            Tab::Problems => "Problems",
            Tab::Examples => "Examples",
            Tab::Report => "Report",
            Tab::MemoryLayout => "Memory layout",
            Tab::Encoding => "Encoding",
            Tab::Code => "Code",
            Tab::Machine => "Machine",
            Tab::Devices => "Devices",
            Tab::Fpu => "FPU",
            Tab::Cp0 => "CP0",
            Tab::Stack => "Stack",
            Tab::Variables => "Variables",
        }
    }

    /// The name in menus and tooltips.
    pub fn menu_title(self) -> &'static str {
        self.title()
    }

    /// The tab's home stage.
    pub fn stage(self) -> Stage {
        match self.group() {
            DockGroup::WriteMain | DockGroup::WriteSide => Stage::Write,
            DockGroup::AssembleMain | DockGroup::AssembleSide => Stage::Assemble,
            DockGroup::RunMain | DockGroup::RunConsole | DockGroup::RunTop | DockGroup::RunBottom => Stage::Run,
        }
    }

    /// The tab's home group.
    pub fn group(self) -> DockGroup {
        match self {
            Tab::Editor => DockGroup::WriteMain,
            Tab::Reference | Tab::Outline | Tab::Problems | Tab::Examples => DockGroup::WriteSide,
            Tab::TextSegment => DockGroup::AssembleMain,
            Tab::Symbols | Tab::Report | Tab::MemoryLayout | Tab::Encoding => DockGroup::AssembleSide,
            Tab::Code => DockGroup::RunMain,
            Tab::Console | Tab::Messages => DockGroup::RunConsole,
            Tab::Inspector | Tab::Pipeline | Tab::Bitmap | Tab::Keyboard | Tab::Machine | Tab::Devices => {
                DockGroup::RunTop
            }
            Tab::Registers | Tab::Memory | Tab::Fpu | Tab::Cp0 | Tab::Stack | Tab::Variables => DockGroup::RunBottom,
        }
    }

    /// The main view of a stage (Editor, Listing, Code).
    pub fn is_primary(self) -> bool {
        matches!(self, Tab::Editor | Tab::TextSegment | Tab::Code)
    }

    /// Not in the default layouts (Bitmap, Keyboard).
    pub fn is_optional(self) -> bool {
        matches!(self, Tab::Bitmap | Tab::Keyboard)
    }

    /// The tab of `stage` that stands in for this one there: Inspector ⇄ Encoding,
    /// Symbols ⇄ Variables, TextSegment ⇄ Code, Problems ⇄ Report.
    pub fn alias_in(self, stage: Stage) -> Option<Tab> {
        let alias = match self {
            Tab::Inspector => Tab::Encoding,
            Tab::Encoding => Tab::Inspector,
            Tab::Symbols => Tab::Variables,
            Tab::Variables => Tab::Symbols,
            Tab::TextSegment => Tab::Code,
            Tab::Code => Tab::TextSegment,
            Tab::Problems => Tab::Report,
            Tab::Report => Tab::Problems,
            _ => return None,
        };
        (self.stage() != stage && alias.stage() == stage).then_some(alias)
    }
}

/// A tab title's badge: `"{title} · {text}"` plus a painted mark.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabBadge {
    pub text: Option<String>,
    pub mark: Option<BadgeMark>,
}

/// The mark painted after a tab title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeMark {
    Error,
    Warn,
    Info,
    Partial,
    ErrorCross,
    WarnTriangle,
}

/// A location in the built-in reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefTarget {
    Instruction(Op),
    /// Pseudo-instruction mnemonic, e.g. `blt`.
    Pseudo(String),
    /// Directive with dot, e.g. `.word`.
    Directive(String),
    Syscall(u32),
    /// Register name with `$`, e.g. `$sp` or `$f12`.
    Register(String),
    /// Topic id from `mips_core::docs::topics()`.
    Topic(String),
    /// Free-text search.
    Search(String),
}

/// Requests a panel makes of the app shell. Processed after all panels draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    // ---- files
    NewFile,
    /// Show an open-file dialog.
    OpenFile,
    OpenPath(PathBuf),
    /// Index into `examples::EXAMPLES`.
    OpenExample(usize),
    Save,
    SaveAs,
    // ---- execution
    Assemble,
    Run,
    Pause,
    Step,
    /// Step Over (F10): like Step, but a call (`jal`, `jalr`, `bal`, `bgezal`,
    /// `bltzal`) runs to completion and execution stops after it returns.
    StepOver,
    /// Step Out (F11): run until the function executing now returns to its caller.
    StepOut,
    StepBack,
    Reset,
    /// Run until the PC reaches this address (temporary breakpoint).
    RunTo(u32),
    // ---- breakpoints
    ToggleBreakpoint(u32),
    /// Toggle a breakpoint on the first instruction generated by a source line.
    ToggleBreakpointAtLine(SourceLoc),
    ClearBreakpoints,
    /// Open the Breakpoints window (the list of every breakpoint).
    ShowBreakpoints,
    // ---- windows
    /// Open the Statistics window (instruction counts and mix).
    ShowStatistics,
    // ---- program input
    /// Text typed into the console for a pending console read (no trailing newline).
    SubmitInput(String),
    // ---- navigation (the shell focuses the tab and fills `Nav`)
    Focus(Tab),
    GotoSource(SourceLoc),
    ShowInMemory(u32),
    ShowInText(u32),
    ShowReference(RefTarget),
    // ---- workbench (PLAN §3 C8)
    /// Show a stage.
    SwitchStage(Stage),
    /// Reset, then Run.
    RunAgain,
    /// Seek forward to the newest recorded step.
    JumpToLatest,
    /// Seek to this step of the recorded history.
    RewindTo(u64),
    /// Show the Console and put the keyboard focus in its input line.
    FocusConsoleInput,
    /// Float a tab in its own window.
    PopOut(Tab),
    /// Select the newest Pipeline row with this PC.
    ShowInPipeline(u32),
    /// Show this address in the Stack tab.
    ShowInStack(u32),
    /// Enable or disable the breakpoint at this address.
    SetBreakpointEnabled(u32, bool),
    /// Open Settings at an option.
    OpenSettingsAt(SettingsFocus),
    /// Show a status note (and, by the notifier's policy, a toast).
    Note(NoteKind, String),
    /// Locate a missing `.include`d file and rewrite the directive.
    LocateInclude(SourceLoc),
    /// Open the export preview sheet, optionally on a format.
    OpenExportSheet(Option<ExportKind>),
    /// Open the Reference window, optionally at a target.
    OpenReferenceWindow(Option<RefTarget>),
}

/// A Listing row selection: an instruction (`Code`) or a data row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListingSelection {
    pub addr: u32,
    pub kind: ListingKind,
}

/// What a Listing row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListingKind {
    Code,
    Data,
}

/// A segment the Listing can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListingSegment {
    Text,
    Data,
    KText,
}

/// Go to a line of the editor and select a span of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorSelect {
    pub loc: SourceLoc,
    /// 1-based column of the first selected character.
    pub column: u32,
    /// Characters selected.
    pub len: u32,
}

/// Navigation requests for specific panels; the target panel reads and clears its field.
#[derive(Clone, Debug, Default)]
pub struct Nav {
    pub editor_line: Option<SourceLoc>,
    pub memory_addr: Option<u32>,
    pub text_addr: Option<u32>,
    pub reference: Option<RefTarget>,
    /// Instruction address the inspector should show (set when a text-segment row is selected).
    pub inspect_addr: Option<u32>,
    /// Written (not consumed) by the Memory panel every frame it is drawn:
    /// `[start, end)` of the rows it currently shows. The shell prefills
    /// File › Export › Memory range… from it; `None` until the panel has drawn.
    pub memory_view: Option<(u32, u32)>,
    /// Written every frame by the Listing; read, not consumed.
    pub listing_selection: Option<ListingSelection>,
    /// Consumed by the Listing.
    pub listing_segment: Option<ListingSegment>,
    /// Consumed by the editor: inserted at the caret as one undo step.
    pub editor_insert: Option<String>,
    /// Consumed by the editor: go to the line and select the span.
    pub editor_select: Option<EditorSelect>,
    /// Consumed by Problems (scroll + flash).
    pub problems_focus: Option<SourceLoc>,
    /// Consumed by Pipeline (the newest row with this PC).
    pub pipeline_select: Option<u32>,
    /// Consumed by Stack.
    pub stack_addr: Option<u32>,
    /// Set by the shell (D25), consumed by the editor: open the Messages popover.
    pub open_messages_popover: bool,
}

/// Run-state information maintained by the app shell.
#[derive(Clone, Debug, Default)]
pub struct RunInfo {
    /// The run loop is active (continuous execution).
    pub running: bool,
    /// Registers as they were when the last step / run started (for change highlighting).
    pub prev_cpu: CpuState,
    /// Byte addresses written since the last step / run started.
    pub recent_writes: HashSet<u32>,
    /// Instructions executed in the last step / run burst.
    pub last_burst: u64,
}

/// Per-tab and per-frame chrome state shared by the workbench and the panels.
///
/// `bottom_inset` and `accessory_hidden` are per tab: the Viewer sets them just
/// before `Panels::tab_ui` for that tab and resets them right after it.
/// `state_edited` is per frame: any panel may set it; the shell reads and
/// clears it after the dock is drawn.
#[derive(Clone, Debug, Default)]
pub struct Chrome {
    /// Height covered at the bottom of the tab (the Compact drawer bar).
    pub bottom_inset: f32,
    /// The tab bar has no room for this tab's accessory.
    pub accessory_hidden: bool,
    /// A panel edited machine state (registers, memory) this frame.
    pub state_edited: bool,
}

/// Everything a panel may read or change while drawing.
pub struct PanelCtx<'a> {
    pub machine: &'a mut Machine,
    pub doc: &'a mut Document,
    pub settings: &'a mut Settings,
    pub log: &'a mut MessageLog,
    pub run: &'a RunInfo,
    pub nav: &'a mut Nav,
    pub actions: &'a mut Vec<Action>,
    pub stage: Stage,
    pub mode: LayoutMode,
    pub ui: &'a UiState,
    pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook,
    pub chrome: &'a mut Chrome,
}

impl PanelCtx<'_> {
    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    /// Whether the user may edit machine state (not running continuously).
    pub fn can_edit_state(&self) -> bool {
        !self.run.running
    }

    /// Record a debugger edit of machine state (it drops the recorded future).
    pub fn mark_state_edited(&mut self) {
        self.chrome.state_edited = true;
    }

    /// Show a status note (pushes [`Action::Note`]).
    pub fn note(&mut self, kind: NoteKind, text: impl Into<String>) {
        self.actions.push(Action::Note(kind, text.into()));
    }
}

/// The one-line notice a tab shows until its owner builds it.
pub fn placeholder(ui: &mut Ui, tab: Tab) {
    ui.add_space(8.0);
    ui.label(RichText::new(format!("The {} tab is not available yet.", tab.title())).weak());
}

/// One instance of every panel.
pub struct Panels {
    pub editor: editor::EditorPanel,
    pub text_segment: text_segment::TextSegmentPanel,
    pub inspector: inspector::InspectorPanel,
    pub registers: registers::RegistersPanel,
    pub memory: memory::MemoryPanel,
    pub stack: stack::StackPanel,
    pub variables: variables::VariablesPanel,
    pub console: console::ConsolePanel,
    pub messages: messages::MessagesPanel,
    pub symbols: symbols::SymbolsPanel,
    pub reference: reference::dock::ReferenceDock,
    pub pipeline: pipeline::PipelinePanel,
    pub bitmap: bitmap::BitmapPanel,
    pub keyboard: keyboard::KeyboardPanel,
    pub outline: outline::OutlinePanel,
    pub problems: problems::ProblemsPanel,
    pub examples: example_list::ExampleListPanel,
    pub report: report::ReportPanel,
    pub layout_map: layout_map::LayoutMapPanel,
    pub encoding: encoding::EncodingPanel,
    pub code_view: code_view::CodeViewPanel,
    pub machine: machine::MachinePanel,
    pub devices: devices::DevicesPanel,
}

impl Panels {
    /// Create every panel.
    pub fn new() -> Self {
        Self {
            editor: editor::EditorPanel::new(),
            text_segment: text_segment::TextSegmentPanel::new(),
            inspector: inspector::InspectorPanel::new(),
            registers: registers::RegistersPanel::new(),
            memory: memory::MemoryPanel::new(),
            stack: stack::StackPanel::new(),
            variables: variables::VariablesPanel::new(),
            console: console::ConsolePanel::new(),
            messages: messages::MessagesPanel::new(),
            symbols: symbols::SymbolsPanel::new(),
            reference: reference::dock::ReferenceDock::new(),
            pipeline: pipeline::PipelinePanel::new(),
            bitmap: bitmap::BitmapPanel::new(),
            keyboard: keyboard::KeyboardPanel::new(),
            outline: outline::OutlinePanel::new(),
            problems: problems::ProblemsPanel::new(),
            examples: example_list::ExampleListPanel::new(),
            report: report::ReportPanel::new(),
            layout_map: layout_map::LayoutMapPanel::new(),
            encoding: encoding::EncodingPanel::new(),
            code_view: code_view::CodeViewPanel::new(),
            machine: machine::MachinePanel::new(),
            devices: devices::DevicesPanel::new(),
        }
    }

    /// Draw a tab's body: one named call per tab.
    pub fn tab_ui(&mut self, tab: Tab, ui: &mut Ui, cx: &mut PanelCtx) {
        match tab {
            Tab::Editor => self.editor.ui(ui, cx),
            Tab::TextSegment => self.text_segment.ui(ui, cx),
            Tab::Inspector => self.inspector.ui(ui, cx),
            Tab::Registers => self.registers.gpr_ui(ui, cx),
            Tab::Memory => self.memory.ui(ui, cx),
            Tab::Console => self.console.ui(ui, cx),
            Tab::Messages => self.messages.ui(ui, cx),
            Tab::Symbols => self.symbols.ui(ui, cx),
            Tab::Reference => self.reference.ui(ui, cx),
            Tab::Pipeline => self.pipeline.ui(ui, cx),
            Tab::Bitmap => self.bitmap.ui(ui, cx),
            Tab::Keyboard => self.keyboard.ui(ui, cx),
            Tab::Outline => self.outline.ui(ui, cx),
            Tab::Problems => self.problems.ui(ui, cx),
            Tab::Examples => self.examples.ui(ui, cx),
            Tab::Report => self.report.ui(ui, cx),
            Tab::MemoryLayout => self.layout_map.ui(ui, cx),
            Tab::Encoding => self.encoding.ui(ui, cx),
            Tab::Code => self.code_view.ui(ui, cx),
            Tab::Machine => self.machine.ui(ui, cx),
            Tab::Devices => self.devices.ui(ui, cx, &mut self.bitmap, &mut self.keyboard),
            Tab::Fpu => self.registers.fpu_ui(ui, cx),
            Tab::Cp0 => self.registers.cp0_ui(ui, cx),
            Tab::Stack => self.stack.ui(ui, cx),
            Tab::Variables => self.variables.ui(ui, cx),
        }
    }

    /// A tab's badge.
    pub fn badge(&self, tab: Tab, cx: &PanelCtx) -> Option<TabBadge> {
        match tab {
            Tab::Editor => self.editor.badge(cx),
            Tab::TextSegment => self.text_segment.badge(cx),
            Tab::Inspector => self.inspector.badge(cx),
            Tab::Registers | Tab::Fpu | Tab::Cp0 => self.registers.badge(tab, cx),
            Tab::Memory => self.memory.badge(cx),
            Tab::Console => self.console.badge(cx),
            Tab::Messages => self.messages.badge(cx),
            Tab::Symbols => self.symbols.badge(cx),
            Tab::Reference => self.reference.badge(cx),
            Tab::Pipeline => self.pipeline.badge(cx),
            Tab::Bitmap => self.bitmap.badge(cx),
            Tab::Keyboard => self.keyboard.badge(cx),
            Tab::Outline => self.outline.badge(cx),
            Tab::Problems => self.problems.badge(cx),
            Tab::Examples => self.examples.badge(cx),
            Tab::Report => self.report.badge(cx),
            Tab::MemoryLayout => self.layout_map.badge(cx),
            Tab::Encoding => self.encoding.badge(cx),
            Tab::Code => self.code_view.badge(cx),
            Tab::Machine => self.machine.badge(cx),
            Tab::Devices => self.devices.badge(cx),
            Tab::Stack => self.stack.badge(cx),
            Tab::Variables => self.variables.badge(cx),
        }
    }

    /// Draw a tab's items in the tab bar (the Viewer provides the slot).
    pub fn tab_bar_accessory(&mut self, tab: Tab, ui: &mut Ui, cx: &mut PanelCtx) {
        match tab {
            Tab::Editor => self.editor.tab_bar_accessory(ui, cx),
            Tab::TextSegment => self.text_segment.tab_bar_accessory(ui, cx),
            Tab::Inspector => self.inspector.tab_bar_accessory(ui, cx),
            Tab::Registers | Tab::Fpu | Tab::Cp0 => self.registers.tab_bar_accessory(ui, cx),
            Tab::Memory => self.memory.tab_bar_accessory(ui, cx),
            Tab::Console => self.console.tab_bar_accessory(ui, cx),
            Tab::Messages => self.messages.tab_bar_accessory(ui, cx),
            Tab::Symbols => self.symbols.tab_bar_accessory(ui, cx),
            Tab::Reference => self.reference.tab_bar_accessory(ui, cx),
            Tab::Pipeline => self.pipeline.tab_bar_accessory(ui, cx),
            Tab::Bitmap => self.bitmap.tab_bar_accessory(ui, cx),
            Tab::Keyboard => self.keyboard.tab_bar_accessory(ui, cx),
            Tab::Outline => self.outline.tab_bar_accessory(ui, cx),
            Tab::Problems => self.problems.tab_bar_accessory(ui, cx),
            Tab::Examples => self.examples.tab_bar_accessory(ui, cx),
            Tab::Report => self.report.tab_bar_accessory(ui, cx),
            Tab::MemoryLayout => self.layout_map.tab_bar_accessory(ui, cx),
            Tab::Encoding => self.encoding.tab_bar_accessory(ui, cx),
            Tab::Code => self.code_view.tab_bar_accessory(ui, cx),
            Tab::Machine => self.machine.tab_bar_accessory(ui, cx),
            Tab::Devices => self.devices.tab_bar_accessory(ui, cx),
            Tab::Stack => self.stack.tab_bar_accessory(ui, cx),
            Tab::Variables => self.variables.tab_bar_accessory(ui, cx),
        }
    }

    /// The Compact layout's one-line Machine strip.
    pub fn machine_strip(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        self.machine.strip(ui, cx);
    }
}

impl Default for Panels {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One stored value, as eframe stores it (RON).
    #[derive(Default)]
    struct OneValue(Option<String>);

    impl eframe::Storage for OneValue {
        fn get_string(&self, _key: &str) -> Option<String> {
            self.0.clone()
        }
        fn set_string(&mut self, _key: &str, value: String) {
            self.0 = Some(value);
        }
        fn remove_string(&mut self, _key: &str) {
            self.0 = None;
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn tab_serde_names_are_stable() {
        let stored = |tab: &Tab| {
            let mut storage = OneValue::default();
            eframe::set_value(&mut storage, "tab", tab);
            storage.0.expect("serializes")
        };
        let names: Vec<String> = Tab::ALL.iter().map(stored).collect();
        assert_eq!(
            names,
            [
                "Editor",
                "TextSegment",
                "Inspector",
                "Registers",
                "Memory",
                "Console",
                "Messages",
                "Symbols",
                "Reference",
                "Pipeline",
                "Bitmap",
                "Keyboard",
                "Outline",
                "Problems",
                "Examples",
                "Report",
                "MemoryLayout",
                "Encoding",
                "Code",
                "Machine",
                "Devices",
                "Fpu",
                "Cp0",
                "Stack",
                "Variables",
            ]
        );
        for (name, tab) in names.into_iter().zip(Tab::ALL) {
            let back: Option<Tab> = eframe::get_value(&OneValue(Some(name)), "tab");
            assert_eq!(back, Some(tab));
        }
    }

    #[test]
    fn tab_tables() {
        for tab in Tab::ALL {
            assert_eq!(Tab::ALL.iter().filter(|&&t| t == tab).count(), 1);
            assert!(!tab.title().is_empty() && !tab.menu_title().is_empty());
        }
        assert_eq!(Tab::TextSegment.title(), "Listing");
        assert_eq!(Tab::MemoryLayout.title(), "Memory layout");
        assert_eq!((Tab::Fpu.title(), Tab::Cp0.title()), ("FPU", "CP0"));
        assert_eq!(Tab::ALL.iter().filter(|t| t.is_primary()).count(), 3);
        for stage in Stage::ALL {
            assert_eq!(Tab::ALL.iter().filter(|t| t.is_primary() && t.stage() == stage).count(), 1, "{stage:?}");
        }
        assert_eq!(Tab::Console.group(), DockGroup::RunConsole);
        assert_eq!(Tab::Report.stage(), Stage::Assemble);
        assert!(Tab::Bitmap.is_optional() && !Tab::Devices.is_optional());
    }

    #[test]
    fn aliases_stand_in_across_stages() {
        assert_eq!(Tab::Inspector.alias_in(Stage::Assemble), Some(Tab::Encoding));
        assert_eq!(Tab::Encoding.alias_in(Stage::Run), Some(Tab::Inspector));
        assert_eq!(Tab::Symbols.alias_in(Stage::Run), Some(Tab::Variables));
        assert_eq!(Tab::TextSegment.alias_in(Stage::Run), Some(Tab::Code));
        assert_eq!(Tab::Problems.alias_in(Stage::Assemble), Some(Tab::Report));
        assert_eq!(Tab::Inspector.alias_in(Stage::Run), None, "already home");
        assert_eq!(Tab::Inspector.alias_in(Stage::Write), None);
        assert_eq!(Tab::Memory.alias_in(Stage::Write), None);
    }
}
