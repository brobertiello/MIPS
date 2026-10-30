//! The workbench: the stage model and the dock that holds every panel (SS §5).
//!
//! Transitional (CONTRACTS): one dock, today's IDE-style layout, is shown in
//! every stage and persisted as `mips.dock`; the stage only decides routing.
//! WORKBENCH-BASE replaces it with the per-stage docks (stub → WORKBENCH-BASE).

pub mod drawer;
pub mod layout;
pub mod viewer;

pub use viewer::Viewer;

use crate::docking;
use crate::panels::{PanelCtx, Panels, Tab};
use eframe::egui::{Rect, Ui};
use egui_dock::{DockArea, DockState, Style};
use serde::{Deserialize, Serialize};

/// The three stages of the workbench.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stage {
    Write,
    Assemble,
    Run,
}

impl Stage {
    pub const ALL: [Stage; 3] = [Stage::Write, Stage::Assemble, Stage::Run];

    /// 1, 2 or 3.
    pub fn number(self) -> u8 {
        match self {
            Stage::Write => 1,
            Stage::Assemble => 2,
            Stage::Run => 3,
        }
    }

    /// "Write", "Assemble" or "Run".
    pub fn label(self) -> &'static str {
        match self {
            Stage::Write => "Write",
            Stage::Assemble => "Assemble",
            Stage::Run => "Run",
        }
    }
}

/// A tab group of a stage's dock (a tab's home).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockGroup {
    WriteMain,
    WriteSide,
    AssembleMain,
    AssembleSide,
    RunMain,
    RunConsole,
    RunTop,
    RunBottom,
}

/// The layout for the content width: ≥ 1360, ≥ 1100, < 1100 points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode {
    Wide,
    Medium,
    Compact,
}

impl LayoutMode {
    /// The mode for a content width in points.
    pub fn of(content_width: f32) -> LayoutMode {
        if content_width >= 1360.0 {
            LayoutMode::Wide
        } else if content_width >= 1100.0 {
            LayoutMode::Medium
        } else {
            LayoutMode::Compact
        }
    }

    /// Page gutter (px): 20 Wide, 16 Medium and Compact.
    pub fn gutter(self) -> f32 {
        match self {
            LayoutMode::Wide => 20.0,
            LayoutMode::Medium | LayoutMode::Compact => 16.0,
        }
    }

    /// Gap between docks (px): 16 Wide, 12 Medium and Compact.
    pub fn gap(self) -> f32 {
        match self {
            LayoutMode::Wide => 16.0,
            LayoutMode::Medium | LayoutMode::Compact => 12.0,
        }
    }
}

/// One stage's dock and how the user changed it. No struct-level serde
/// default: a stage whose dock fails to decode gets its default layout.
#[derive(Clone, Serialize, Deserialize)]
pub struct StageLayout {
    pub dock: DockState<Tab>,
    /// A split was dragged: stop px anchoring until Reset layout.
    #[serde(default)]
    pub user_sized: bool,
    /// View ▸ Console / Machine dock / Registers dock unticked.
    #[serde(default)]
    pub hidden_groups: Vec<DockGroup>,
    /// Tabs hidden with `Command::ToggleTab`; normalisation never re-adds them.
    #[serde(default)]
    pub hidden_tabs: Vec<Tab>,
}

impl StageLayout {
    /// A layout with this dock and nothing changed by the user.
    pub fn new(dock: DockState<Tab>) -> Self {
        Self { dock, user_sized: false, hidden_groups: Vec::new(), hidden_tabs: Vec::new() }
    }
}

/// Every stage's layout, for the "Layout reset" Undo.
#[derive(Clone)]
pub struct WorkbenchSnapshot {
    pub write: StageLayout,
    pub assemble: StageLayout,
    pub run: StageLayout,
    pub run_compact: StageLayout,
}

/// The stage shown and every stage's dock.
pub struct Workbench {
    pub stage: Stage,
    pub write: StageLayout,
    pub assemble: StageLayout,
    pub run: StageLayout,
    pub run_compact: StageLayout,
    pub mode: LayoutMode,
    /// The Compact console drawer is open (not persisted).
    pub drawer_open: bool,
    /// The drawer's tab: Console or Messages.
    pub drawer_tab: Tab,
    /// Show the one-time "layout reset" notice.
    pub migrated_notice: bool,
}

impl Default for Workbench {
    fn default() -> Self {
        Self::new()
    }
}

fn empty_layout() -> StageLayout {
    StageLayout::new(DockState::new(Vec::new()))
}

/// The tabs whose home is `group`.
fn group_tabs(group: DockGroup) -> impl Iterator<Item = Tab> {
    Tab::ALL.into_iter().filter(move |t| t.group() == group)
}

impl Workbench {
    /// The default layout, stage Write. Stub → WORKBENCH-BASE: one shared dock
    /// (held in `write`) instead of the per-stage trees of SS §5.3.
    pub fn new() -> Self {
        // stub → WORKBENCH-BASE
        Self {
            stage: Stage::Write,
            write: StageLayout::new(layout::default_layout()),
            assemble: empty_layout(),
            run: empty_layout(),
            run_compact: empty_layout(),
            mode: LayoutMode::Wide,
            drawer_open: false,
            drawer_tab: Tab::Console,
            migrated_notice: false,
        }
    }

    /// The dock of the active stage. Stub → WORKBENCH-BASE: the one dock in every stage.
    pub fn dock(&self) -> &DockState<Tab> {
        // stub → WORKBENCH-BASE
        &self.write.dock
    }

    /// The dock of the active stage, mutably.
    pub fn dock_mut(&mut self) -> &mut DockState<Tab> {
        // stub → WORKBENCH-BASE
        &mut self.write.dock
    }

    /// A stage's layout (Run uses `run_compact` in the Compact mode).
    pub fn layout_for(&mut self, stage: Stage) -> &mut StageLayout {
        // stub → WORKBENCH-BASE
        match stage {
            Stage::Write => &mut self.write,
            Stage::Assemble => &mut self.assemble,
            Stage::Run if self.mode == LayoutMode::Compact => &mut self.run_compact,
            Stage::Run => &mut self.run,
        }
    }

    /// Show a stage.
    pub fn switch(&mut self, stage: Stage) {
        self.stage = stage;
    }

    /// Bring `tab` to the front: in place when it has an alias in the current
    /// stage, else in its home stage. Stub → WORKBENCH-BASE: the tab itself is
    /// focused in the one dock (never its alias), so no feature is hidden.
    pub fn focus(&mut self, tab: Tab) {
        // stub → WORKBENCH-BASE
        if tab.alias_in(self.stage).is_none() {
            self.stage = tab.stage();
        }
        let stage = self.stage;
        self.layout_for(stage).hidden_tabs.retain(|&t| t != tab);
        docking::focus(self.dock_mut(), tab);
    }

    /// Whether `tab` is in the dock.
    pub fn is_open(&self, tab: Tab) -> bool {
        // stub → WORKBENCH-BASE
        docking::is_open(self.dock(), tab)
    }

    /// Whether `tab` is in the dock and the front tab of its group (drawn).
    pub fn is_active(&self, tab: Tab) -> bool {
        // stub → WORKBENCH-BASE
        docking::is_active(self.dock(), tab)
    }

    /// Hide an open tab, or show a hidden one.
    pub fn toggle_tab(&mut self, tab: Tab) {
        // stub → WORKBENCH-BASE: hidden_tabs and the home group.
        docking::toggle(self.dock_mut(), tab);
    }

    /// Hide or show every tab of a dock group (View ▸ Console / Machine dock / Registers dock).
    pub fn toggle_group(&mut self, g: DockGroup) {
        // stub → WORKBENCH-BASE: rebuild the leaf at its designed position.
        if self.write.hidden_groups.contains(&g) {
            self.write.hidden_groups.retain(|&h| h != g);
            for tab in group_tabs(g).filter(|t| !t.is_optional()) {
                if !self.is_open(tab) {
                    docking::focus(self.dock_mut(), tab);
                }
            }
        } else {
            self.write.hidden_groups.push(g);
            for tab in group_tabs(g) {
                docking::close(self.dock_mut(), tab);
            }
        }
    }

    /// The View menu's group toggles: (group, label, shown).
    pub fn view_toggles(&self) -> Vec<(DockGroup, &'static str, bool)> {
        // stub → WORKBENCH-BASE
        [
            (DockGroup::RunConsole, "Console"),
            (DockGroup::RunTop, "Machine dock"),
            (DockGroup::RunBottom, "Registers dock"),
        ]
        .into_iter()
        .map(|(g, label)| (g, label, !self.write.hidden_groups.contains(&g)))
        .collect()
    }

    /// Restore the default layout of a stage (`None` = every stage).
    pub fn reset(&mut self, stage: Option<Stage>) {
        // stub → WORKBENCH-BASE: per stage.
        let _ = stage;
        self.write = StageLayout::new(layout::default_layout());
        for layout in [&mut self.assemble, &mut self.run, &mut self.run_compact] {
            layout.user_sized = false;
            layout.hidden_groups.clear();
            layout.hidden_tabs.clear();
        }
    }

    /// Every stage's layout, for the "Layout reset" Undo.
    pub fn snapshot(&self) -> WorkbenchSnapshot {
        // stub → WORKBENCH-BASE
        WorkbenchSnapshot {
            write: self.write.clone(),
            assemble: self.assemble.clone(),
            run: self.run.clone(),
            run_compact: self.run_compact.clone(),
        }
    }

    /// Put back a snapshot.
    pub fn restore(&mut self, s: WorkbenchSnapshot) {
        // stub → WORKBENCH-BASE
        self.write = s.write;
        self.assemble = s.assemble;
        self.run = s.run;
        self.run_compact = s.run_compact;
    }

    /// Float a tab in its own window (70 % of the body, centred).
    pub fn pop_out(&mut self, tab: Tab, body: Rect) {
        // stub → WORKBENCH-BASE: re-dock on close.
        docking::focus(self.dock_mut(), tab);
        if let Some(path) = self.dock().find_tab(&tab) {
            let rect = Rect::from_center_size(body.center(), body.size() * 0.7);
            self.dock_mut().detach_tab(path, rect);
        }
    }

    /// Px anchoring and normalisation before the dock is drawn.
    pub fn prepare(&mut self, body: Rect, mode: LayoutMode) {
        // stub → WORKBENCH-BASE
        let _ = body;
        self.mode = mode;
    }

    /// Draw the body: the dock with every panel (the one call the shell makes for it).
    pub fn show(&mut self, ui: &mut Ui, panels: &mut Panels, cx: &mut PanelCtx) {
        // stub → WORKBENCH-BASE: canvas grid, per-stage DockArea id and style, leaf frames.
        let style = Style::from_egui(ui.style().as_ref());
        let mut viewer = Viewer::new(panels, cx);
        DockArea::new(&mut self.write.dock)
            .style(style)
            .show_leaf_close_all_buttons(false)
            .show_inside(ui, &mut viewer);
    }

    /// Called every frame: the program waits for console input (Compact opens the drawer).
    pub fn set_input_waiting(&mut self, waiting: bool) {
        // stub → WORKBENCH
        let _ = waiting;
    }

    /// After the frame: notice dragged splits.
    pub fn after_frame(&mut self) {
        // stub → WORKBENCH-BASE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_modes_follow_the_content_width() {
        assert_eq!(LayoutMode::of(1440.0), LayoutMode::Wide);
        assert_eq!(LayoutMode::of(1280.0), LayoutMode::Medium);
        assert_eq!(LayoutMode::of(1024.0), LayoutMode::Compact);
        assert_eq!((LayoutMode::Wide.gutter(), LayoutMode::Wide.gap()), (20.0, 16.0));
        assert_eq!(Stage::ALL.map(Stage::number), [1, 2, 3]);
        assert_eq!(Stage::Assemble.label(), "Assemble");
    }

    #[test]
    fn transitional_workbench_routes_through_one_dock() {
        let mut wb = Workbench::new();
        assert_eq!(wb.stage, Stage::Write);
        wb.focus(Tab::Inspector);
        assert_eq!(wb.stage, Stage::Run);
        assert!(wb.is_active(Tab::Inspector));
        // The Listing has an alias in Run: the stage stays, the tab itself comes to the front.
        wb.focus(Tab::TextSegment);
        assert_eq!(wb.stage, Stage::Run);
        assert!(wb.is_active(Tab::TextSegment));
        wb.switch(Stage::Assemble);
        assert_eq!(wb.stage, Stage::Assemble);
        wb.toggle_tab(Tab::Pipeline);
        assert!(!wb.is_open(Tab::Pipeline));
        let snapshot = wb.snapshot();
        wb.reset(None);
        assert!(wb.is_open(Tab::Pipeline));
        wb.restore(snapshot);
        assert!(!wb.is_open(Tab::Pipeline));
        wb.toggle_group(DockGroup::RunConsole);
        assert!(!wb.is_open(Tab::Console) && !wb.is_open(Tab::Messages));
        assert_eq!(wb.view_toggles()[0], (DockGroup::RunConsole, "Console", false));
        wb.toggle_group(DockGroup::RunConsole);
        assert!(wb.is_open(Tab::Console) && wb.is_open(Tab::Messages));
    }
}
