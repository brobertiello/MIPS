//! Application shell: menus, toolbar, dock layout, run loop, file handling.
//! OWNED BY: GUI shell agent — see DESIGN.md. This is a minimal compiling
//! skeleton showing how panels are wired into the dock.

use crate::document::Document;
use crate::panels::{
    Action, MessageLog, Nav, PanelCtx, RunInfo, Tab, bitmap, console, editor, inspector, keyboard, memory, messages,
    pipeline, reference, registers, symbols, text_segment,
};
use crate::settings::Settings;
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};
use mips_core::Machine;

/// One instance of every panel.
#[derive(Default)]
pub struct Panels {
    pub editor: editor::EditorPanel,
    pub messages: messages::MessagesPanel,
    pub text_segment: text_segment::TextSegmentPanel,
    pub inspector: inspector::InspectorPanel,
    pub symbols: symbols::SymbolsPanel,
    pub registers: registers::RegistersPanel,
    pub memory: memory::MemoryPanel,
    pub pipeline: pipeline::PipelinePanel,
    pub reference: reference::ReferencePanel,
    pub console: console::ConsolePanel,
    pub bitmap: bitmap::BitmapPanel,
    pub keyboard: keyboard::KeyboardPanel,
}

pub struct MipsApp {
    machine: Machine,
    doc: Document,
    settings: Settings,
    log: MessageLog,
    run: RunInfo,
    nav: Nav,
    actions: Vec<Action>,
    dock: DockState<Tab>,
    panels: Panels,
}

/// The default IDE-style layout.
pub fn default_layout() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Editor, Tab::TextSegment]);
    let tree = dock.main_surface_mut();
    let [left, right] = tree.split_right(NodeIndex::root(), 0.58, vec![Tab::Registers]);
    tree.split_below(left, 0.68, vec![Tab::Console, Tab::Messages, Tab::Pipeline]);
    let [_regs, lower_right] = tree.split_below(right, 0.45, vec![Tab::Memory, Tab::Symbols]);
    tree.split_below(lower_right, 0.5, vec![Tab::Inspector, Tab::Reference, Tab::Bitmap, Tab::Keyboard]);
    dock
}

impl MipsApp {
    pub fn new(_cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::default();
        Self {
            machine: Machine::new(settings.machine.clone()),
            doc: Document::new(crate::examples::default_program().to_string(), None),
            settings,
            log: MessageLog::default(),
            run: RunInfo::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            dock: default_layout(),
            panels: Panels::default(),
        }
    }
}

struct Viewer<'a> {
    panels: &'a mut Panels,
    cx: PanelCtx<'a>,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("mips-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let cx = &mut self.cx;
        let p = &mut *self.panels;
        match tab {
            Tab::Editor => p.editor.ui(ui, cx),
            Tab::TextSegment => p.text_segment.ui(ui, cx),
            Tab::Inspector => p.inspector.ui(ui, cx),
            Tab::Registers => p.registers.ui(ui, cx),
            Tab::Memory => p.memory.ui(ui, cx),
            Tab::Console => p.console.ui(ui, cx),
            Tab::Messages => p.messages.ui(ui, cx),
            Tab::Symbols => p.symbols.ui(ui, cx),
            Tab::Reference => p.reference.ui(ui, cx),
            Tab::Pipeline => p.pipeline.ui(ui, cx),
            Tab::Bitmap => p.bitmap.ui(ui, cx),
            Tab::Keyboard => p.keyboard.ui(ui, cx),
        }
    }
}

impl eframe::App for MipsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("File", |ui| {
                    if ui.button("New").clicked() {
                        self.actions.push(Action::NewFile);
                    }
                });
            });
        });

        let style = Style::from_egui(ui.style().as_ref());
        let mut viewer = Viewer {
            panels: &mut self.panels,
            cx: PanelCtx {
                machine: &mut self.machine,
                doc: &mut self.doc,
                settings: &mut self.settings,
                log: &mut self.log,
                run: &self.run,
                nav: &mut self.nav,
                actions: &mut self.actions,
            },
        };
        DockArea::new(&mut self.dock).style(style).show_inside(ui, &mut viewer);

        self.actions.clear();
    }
}
