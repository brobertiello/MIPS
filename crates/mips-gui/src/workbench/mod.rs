//! The workbench: the stage model and one dock per stage (SS §5).
//!
//! Each stage keeps its own [`StageLayout`] with the default tree of SS §5.3.
//! Every frame the active stage's dock is kept to the normalisation rules of
//! SS §5.5 ([`layout::normalize`]); tabs hidden with `ToggleTab` stay hidden
//! until Focus, Go to panel or Reset layout shows them again.
//!
//! WORKBENCH (wave 7) adds px anchoring, the Medium / Compact layouts, the
//! console drawer, More ▾ and the merged-dock caption. Until then every width
//! draws the Wide trees ([`COMPACT_RUN_DOCK`]).

pub mod drawer;
pub mod layout;
pub mod viewer;

pub use viewer::Viewer;

use crate::panels::{PanelCtx, Panels, Tab};
use eframe::egui::{Rect, Ui};
use egui_dock::DockState;
use layout::DockKind;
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

/// Whether the Run stage swaps to its merged Compact dock below 1100 points.
/// WORKBENCH (wave 7) turns it on together with the console drawer; until
/// then every width draws the Wide trees.
pub const COMPACT_RUN_DOCK: bool = false;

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
    /// What each group hidden with the View toggles showed in each dock, so
    /// it comes back the same way (not persisted).
    group_memory: Vec<GroupMemory>,
}

/// A dock group as it was when the View toggles hid it.
#[derive(Clone, Debug)]
struct GroupMemory {
    kind: DockKind,
    group: DockGroup,
    /// Its leaf's front tab, when that was one of the group's.
    front: Option<Tab>,
    /// The optional tabs (Bitmap, Keyboard) it held: they are not in the
    /// default layout, so only this brings them back.
    optional: Vec<Tab>,
}

impl Default for Workbench {
    fn default() -> Self {
        Self::new()
    }
}

/// A dock's default layout: the Wide px targets (Compact for the merged dock)
/// for the reference body.
fn fresh(kind: DockKind) -> StageLayout {
    layout::default_layout(kind, if kind.compact { LayoutMode::Compact } else { LayoutMode::Wide })
}

impl Workbench {
    /// The default layouts of SS §5.3, stage Write.
    pub fn new() -> Self {
        Self {
            stage: Stage::Write,
            write: fresh(DockKind::of(Stage::Write)),
            assemble: fresh(DockKind::of(Stage::Assemble)),
            run: fresh(DockKind::of(Stage::Run)),
            run_compact: fresh(DockKind::RUN_COMPACT),
            mode: LayoutMode::Wide,
            drawer_open: false,
            drawer_tab: Tab::Console,
            migrated_notice: false,
            group_memory: Vec::new(),
        }
    }

    /// The dock a stage shows now: Run uses the merged dock in the Compact mode.
    pub fn kind_of(&self, stage: Stage) -> DockKind {
        DockKind { stage, compact: stage == Stage::Run && COMPACT_RUN_DOCK && self.mode == LayoutMode::Compact }
    }

    /// The dock shown now.
    pub fn active_kind(&self) -> DockKind {
        self.kind_of(self.stage)
    }

    /// Both docks of a stage (Run has the Wide and the merged Compact one).
    fn kinds_of(stage: Stage) -> Vec<DockKind> {
        match stage {
            Stage::Run => vec![DockKind::of(Stage::Run), DockKind::RUN_COMPACT],
            stage => vec![DockKind::of(stage)],
        }
    }

    /// The layout of a dock.
    pub fn kind_layout(&self, kind: DockKind) -> &StageLayout {
        match (kind.stage, kind.compact) {
            (Stage::Write, _) => &self.write,
            (Stage::Assemble, _) => &self.assemble,
            (Stage::Run, false) => &self.run,
            (Stage::Run, true) => &self.run_compact,
        }
    }

    /// The layout of a dock, mutably.
    pub fn kind_layout_mut(&mut self, kind: DockKind) -> &mut StageLayout {
        match (kind.stage, kind.compact) {
            (Stage::Write, _) => &mut self.write,
            (Stage::Assemble, _) => &mut self.assemble,
            (Stage::Run, false) => &mut self.run,
            (Stage::Run, true) => &mut self.run_compact,
        }
    }

    /// The px targets used when a leaf has to be rebuilt in a dock.
    fn mode_for(&self, kind: DockKind) -> LayoutMode {
        if kind.compact { LayoutMode::Compact } else { self.mode }
    }

    /// The dock of the active stage (`run_compact` when Run is shown in the Compact mode).
    pub fn dock(&self) -> &DockState<Tab> {
        &self.kind_layout(self.active_kind()).dock
    }

    /// The dock of the active stage, mutably.
    pub fn dock_mut(&mut self) -> &mut DockState<Tab> {
        let kind = self.active_kind();
        &mut self.kind_layout_mut(kind).dock
    }

    /// A stage's layout (Run uses `run_compact` in the Compact mode).
    pub fn layout_for(&mut self, stage: Stage) -> &mut StageLayout {
        let kind = self.kind_of(stage);
        self.kind_layout_mut(kind)
    }

    /// Show a stage.
    pub fn switch(&mut self, stage: Stage) {
        self.stage = stage;
    }

    /// The tab that stands for `tab` here: its alias in the current stage
    /// (Inspector ⇄ Encoding, Symbols ⇄ Variables, Listing ⇄ Code,
    /// Problems ⇄ Report), else the tab itself.
    pub fn resolve(&self, tab: Tab) -> Tab {
        if tab.stage() == self.stage { tab } else { tab.alias_in(self.stage).unwrap_or(tab) }
    }

    /// Bring `tab` to the front (SS §5.7): its alias in place when the current
    /// stage has one, else the tab itself in its home stage. A hidden tab (or
    /// a tab of a hidden group) is shown again. In the Compact Run dock the
    /// console tabs open the drawer.
    pub fn focus(&mut self, tab: Tab) {
        let tab = self.resolve(tab);
        self.stage = tab.stage();
        let kind = self.kind_of(tab.stage());
        if !kind.holds(tab) {
            self.drawer_open = true;
            self.drawer_tab = tab;
            return;
        }
        self.show_tab(kind, tab);
    }

    /// Make `tab` visible in the dock `kind` and bring it to the front.
    fn show_tab(&mut self, kind: DockKind, tab: Tab) {
        let group = tab.group();
        if self.kind_layout(kind).hidden_groups.contains(&group) {
            self.set_group_shown(group, true);
        }
        for twin in Self::kinds_of(kind.stage) {
            self.kind_layout_mut(twin).hidden_tabs.retain(|&t| t != tab);
        }
        let mode = self.mode_for(kind);
        let layout = self.kind_layout_mut(kind);
        match layout.dock.find_tab(&tab) {
            Some(path) => {
                let _ = layout.dock.set_active_tab(path);
                layout.dock.set_focused_node_and_surface(path.node_path());
            }
            None if tab.is_primary() => *layout = fresh(kind),
            None => {
                layout::place(&mut layout.dock, kind, tab, mode, true);
            }
        }
    }

    /// Whether `tab` is open in its home stage's dock (the console tabs of the
    /// Compact Run dock live in the drawer).
    pub fn is_open(&self, tab: Tab) -> bool {
        let kind = self.kind_of(tab.stage());
        let layout = self.kind_layout(kind);
        if kind.holds(tab) {
            layout.dock.find_tab(&tab).is_some()
        } else {
            !layout.hidden_groups.contains(&tab.group())
        }
    }

    /// Whether `tab` is drawn: its stage is shown and it is the front tab of
    /// its leaf (or of the open drawer).
    pub fn is_active(&self, tab: Tab) -> bool {
        if tab.stage() != self.stage {
            return false;
        }
        let kind = self.active_kind();
        if !kind.holds(tab) {
            return self.drawer_open && self.drawer_tab == tab;
        }
        let dock = self.dock();
        dock.find_tab(&tab).is_some_and(|path| dock.leaf(path.node_path()).is_ok_and(|leaf| leaf.active == path.tab))
    }

    /// Hide an open tab (it stays hidden, also through normalisation, until
    /// Focus, Go to panel or Reset layout), or show a hidden one in its home
    /// group. The stage does not change. A primary tab is always shown.
    pub fn toggle_tab(&mut self, tab: Tab) {
        let kind = self.kind_of(tab.stage());
        if !kind.holds(tab) {
            return;
        }
        if self.kind_layout(kind).dock.find_tab(&tab).is_none() {
            self.show_tab(kind, tab);
            return;
        }
        if tab.is_primary() {
            return;
        }
        for twin in Self::kinds_of(kind.stage) {
            let layout = self.kind_layout_mut(twin);
            if let Some(path) = layout.dock.find_tab(&tab) {
                layout.dock.remove_tab(path);
            }
            if twin.holds(tab) && !layout.hidden_tabs.contains(&tab) {
                layout.hidden_tabs.push(tab);
            }
        }
    }

    /// Hide or show every tab of a dock group (View ▸ Console / Machine dock /
    /// Registers dock). Showing rebuilds the leaf at its designed position
    /// (SS §5.6) with its front tab from before.
    pub fn toggle_group(&mut self, g: DockGroup) {
        let hidden = self.kind_layout(self.kind_of(layout::group_stage(g))).hidden_groups.contains(&g);
        self.set_group_shown(g, hidden);
    }

    fn set_group_shown(&mut self, g: DockGroup, show: bool) {
        let tabs = layout::group_tabs(g);
        if tabs.iter().any(|t| t.is_primary()) {
            return;
        }
        for kind in Self::kinds_of(layout::group_stage(g)) {
            let mode = self.mode_for(kind);
            let at = self.group_memory.iter().position(|m| m.kind == kind && m.group == g);
            if show {
                let memory = at.map(|i| self.group_memory.remove(i));
                let layout = self.kind_layout_mut(kind);
                layout.hidden_groups.retain(|&h| h != g);
                let optional = memory.as_ref().map_or(&[][..], |m| &m.optional[..]);
                let missing: Vec<Tab> = tabs
                    .iter()
                    .chain(optional)
                    .copied()
                    .filter(|&t| {
                        kind.holds(t) && !layout.hidden_tabs.contains(&t) && layout.dock.find_tab(&t).is_none()
                    })
                    .collect();
                for &t in &missing {
                    layout::place(&mut layout.dock, kind, t, mode, false);
                }
                let front = memory.and_then(|m| m.front).filter(|t| missing.contains(t)).or(missing.first().copied());
                if let Some(path) = front.and_then(|t| layout.dock.find_tab(&t)) {
                    let _ = layout.dock.set_active_tab(path);
                }
            } else {
                let layout = self.kind_layout_mut(kind);
                let front = layout::home_leaf(layout.dock.main_surface(), kind, kind.home(tabs[0]))
                    .and_then(|n| layout.dock.main_surface().leaf(n).ok())
                    .and_then(|leaf| leaf.tabs.get(leaf.active.0).copied())
                    .filter(|t| t.group() == g);
                let optional: Vec<Tab> = layout
                    .dock
                    .iter_all_tabs()
                    .map(|(_, &t)| t)
                    .filter(|t| t.group() == g && t.is_optional())
                    .collect();
                let was_hidden = layout.hidden_groups.contains(&g);
                if !was_hidden {
                    layout.hidden_groups.push(g);
                }
                layout.dock.retain_tabs(|t| t.group() != g);
                // A group hidden already keeps what it showed before.
                if !was_hidden || at.is_none() {
                    if let Some(i) = at {
                        self.group_memory.remove(i);
                    }
                    self.group_memory.push(GroupMemory { kind, group: g, front, optional });
                }
            }
        }
    }

    /// The View menu's group toggles: (group, label, shown).
    pub fn view_toggles(&self) -> Vec<(DockGroup, &'static str, bool)> {
        let run = self.kind_layout(self.kind_of(Stage::Run));
        [
            (DockGroup::RunConsole, "Console"),
            (DockGroup::RunTop, "Machine dock"),
            (DockGroup::RunBottom, "Registers dock"),
        ]
        .into_iter()
        .map(|(g, label)| (g, label, !run.hidden_groups.contains(&g)))
        .collect()
    }

    /// Restore the default layout of a stage (`None` = every stage). This also
    /// clears the hidden groups and tabs and `user_sized`.
    pub fn reset(&mut self, stage: Option<Stage>) {
        for s in Stage::ALL.into_iter().filter(|&s| stage.is_none_or(|x| x == s)) {
            for kind in Self::kinds_of(s) {
                *self.kind_layout_mut(kind) = fresh(kind);
            }
            self.group_memory.retain(|m| m.kind.stage != s);
        }
    }

    /// Every stage's layout, for the "Layout reset" Undo.
    pub fn snapshot(&self) -> WorkbenchSnapshot {
        WorkbenchSnapshot {
            write: self.write.clone(),
            assemble: self.assemble.clone(),
            run: self.run.clone(),
            run_compact: self.run_compact.clone(),
        }
    }

    /// Put back a snapshot.
    pub fn restore(&mut self, s: WorkbenchSnapshot) {
        self.write = s.write;
        self.assemble = s.assemble;
        self.run = s.run;
        self.run_compact = s.run_compact;
    }

    /// Float a tab in a window of its stage's dock, 70 % of the body and
    /// centred on it (SS §5.6), showing that stage. Primary tabs never float.
    /// Closing the window's tab docks it again in its home group.
    pub fn pop_out(&mut self, tab: Tab, body: Rect) {
        let kind = self.kind_of(tab.stage());
        if tab.is_primary() || !kind.holds(tab) {
            return;
        }
        self.stage = tab.stage();
        self.show_tab(kind, tab);
        let dock = &mut self.kind_layout_mut(kind).dock;
        let Some(path) = dock.find_tab(&tab).filter(|p| p.surface.is_main()) else {
            return;
        };
        let rect = Rect::from_center_size(body.center(), body.size() * 0.7);
        let surface = dock.detach_tab(path, rect);
        if let Some(window) = dock.get_window_state_mut(surface) {
            window.set_size(rect.size());
        }
    }

    /// Keep the active dock to the normalisation rules (SS §5.5); a dock that
    /// cannot be repaired gets its default layout.
    fn normalize_active(&mut self) {
        let kind = self.active_kind();
        let mode = self.mode_for(kind);
        let layout = self.kind_layout_mut(kind);
        if !layout::normalize(layout, kind, mode) {
            *layout = fresh(kind);
        }
    }

    /// Before the dock is drawn: the layout mode and normalisation.
    pub fn prepare(&mut self, body: Rect, mode: LayoutMode) {
        // stub → WORKBENCH: px anchoring of the split fractions to `body`.
        let _ = body;
        self.mode = mode;
        self.normalize_active();
    }

    /// Draw the body (the one call the shell makes for it): the canvas grid,
    /// the active stage's DockArea with the workbench chrome, the leaf frames,
    /// and the per-tab Chrome protocol with its tab-bar accessories (C8).
    pub fn show(&mut self, ui: &mut Ui, panels: &mut Panels, cx: &mut PanelCtx) {
        let body = ui.available_rect_before_wrap();
        self.normalize_active();
        let kind = self.active_kind();
        let mode = self.mode_for(kind);
        let p = crate::theme::palette(ui);
        ui.painter().rect_filled(body, 0.0, p.canvas);
        crate::wb::canvas::grid(ui.painter(), body, &p);
        let style = viewer::dock_style(ui.style(), &p, &crate::wb::metrics::metrics(ui), mode);
        let bar_h = style.tab_bar.height;
        let layout = self.kind_layout_mut(kind);
        let mut viewer = Viewer::new(panels, cx).for_dock(&layout.dock, ui);
        viewer::dock_area(&mut layout.dock, kind, style, body).show_inside(ui, &mut viewer);
        let closed = viewer.take_closed();
        viewer::paint_leaf_frames(ui.painter(), &layout.dock, &p, bar_h);
        // A tab closed in a floating window docks again in its home group.
        for tab in closed {
            if !tab.is_optional() && kind.holds(tab) && layout.dock.find_tab(&tab).is_none() {
                layout::place(&mut layout.dock, kind, tab, mode, true);
            }
        }
        self.normalize_active();
    }

    /// Called every frame: the program waits for console input (Compact opens the drawer).
    pub fn set_input_waiting(&mut self, waiting: bool) {
        // stub → WORKBENCH
        let _ = waiting;
    }

    /// After the frame: notice dragged splits.
    pub fn after_frame(&mut self) {
        // stub → WORKBENCH: a dragged split marks the stage user_sized (SS §5.4).
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf_of(dock: &DockState<Tab>, tab: Tab) -> Vec<Tab> {
        let path = dock.find_tab(&tab).expect("tab open");
        dock.leaf(path.node_path()).unwrap().tabs.clone()
    }

    #[test]
    fn layout_modes_follow_the_content_width() {
        assert_eq!(LayoutMode::of(1440.0), LayoutMode::Wide);
        assert_eq!(LayoutMode::of(1280.0), LayoutMode::Medium);
        assert_eq!(LayoutMode::of(1024.0), LayoutMode::Compact);
        assert_eq!((LayoutMode::Wide.gutter(), LayoutMode::Wide.gap()), (20.0, 16.0));
        assert_eq!(Stage::ALL.map(Stage::number), [1, 2, 3]);
        assert_eq!(Stage::Assemble.label(), "Assemble");
    }

    /// Each stage has its own dock: focus switches to a tab's home stage,
    /// toggles and Reset layout work per stage (replaces the transitional
    /// `transitional_workbench_routes_through_one_dock`, PLAN §9.1 R7).
    #[test]
    fn stages_have_their_own_docks() {
        let mut wb = Workbench::new();
        assert_eq!(wb.stage, Stage::Write);
        assert!(wb.dock().find_tab(&Tab::Editor).is_some() && wb.dock().find_tab(&Tab::Code).is_none());
        wb.focus(Tab::Inspector);
        assert_eq!(wb.stage, Stage::Run);
        assert!(wb.is_active(Tab::Inspector) && !wb.is_active(Tab::Editor));
        // The Listing has an alias in Run: the Code view comes to the front, the stage stays.
        wb.focus(Tab::TextSegment);
        assert_eq!(wb.stage, Stage::Run);
        assert!(wb.is_active(Tab::Code));
        wb.switch(Stage::Assemble);
        assert_eq!(wb.stage, Stage::Assemble);
        wb.toggle_tab(Tab::Pipeline);
        assert!(!wb.is_open(Tab::Pipeline) && wb.run.hidden_tabs == [Tab::Pipeline]);
        assert_eq!(wb.stage, Stage::Assemble, "toggling never switches the stage");
        let snapshot = wb.snapshot();
        wb.reset(None);
        assert!(wb.is_open(Tab::Pipeline) && wb.run.hidden_tabs.is_empty());
        wb.restore(snapshot);
        assert!(!wb.is_open(Tab::Pipeline));
        wb.toggle_tab(Tab::Pipeline);
        assert!(wb.is_open(Tab::Pipeline));
        assert_eq!(leaf_of(&wb.run.dock, Tab::Pipeline), layout::RUN_TOP.to_vec(), "back in its place");
        // The main view cannot be hidden.
        wb.toggle_tab(Tab::Editor);
        assert!(wb.is_open(Tab::Editor));
    }

    #[test]
    fn group_toggles_hide_and_rebuild_the_leaf() {
        let mut wb = Workbench::new();
        wb.focus(Tab::Messages);
        wb.toggle_group(DockGroup::RunConsole);
        assert!(!wb.is_open(Tab::Console) && !wb.is_open(Tab::Messages));
        assert_eq!(wb.view_toggles()[0], (DockGroup::RunConsole, "Console", false));
        assert_eq!(wb.view_toggles()[1], (DockGroup::RunTop, "Machine dock", true));
        // Normalisation keeps a hidden group hidden.
        wb.normalize_active();
        assert!(!wb.is_open(Tab::Console));
        wb.toggle_group(DockGroup::RunConsole);
        assert_eq!(leaf_of(&wb.run.dock, Tab::Console), layout::RUN_CONSOLE.to_vec());
        assert!(wb.is_active(Tab::Messages), "the front tab from before");
        let code = wb.run.dock.main_surface().find_tab(&Tab::Code).unwrap().0;
        let console = wb.run.dock.main_surface().find_tab(&Tab::Console).unwrap().0;
        assert_eq!(code.parent(), console.parent(), "below the Code view again");
        // Focusing a tab of a hidden group shows the group.
        wb.toggle_group(DockGroup::RunBottom);
        assert!(!wb.is_open(Tab::Registers));
        wb.focus(Tab::Stack);
        assert!(wb.is_active(Tab::Stack) && wb.is_open(Tab::Registers));
        assert!(wb.view_toggles().iter().all(|&(_, _, shown)| shown));
        // An optional tab the group held comes back with it, in front as before.
        wb.focus(Tab::Bitmap);
        wb.toggle_group(DockGroup::RunTop);
        assert!(!wb.is_open(Tab::Bitmap) && !wb.is_open(Tab::Machine));
        wb.toggle_group(DockGroup::RunTop);
        assert_eq!(leaf_of(&wb.run.dock, Tab::Bitmap), [layout::RUN_TOP.as_slice(), &[Tab::Bitmap]].concat());
        assert!(wb.is_active(Tab::Bitmap));
        // Hiding twice keeps what the group showed; Reset layout forgets it.
        wb.focus(Tab::Keyboard);
        wb.toggle_group(DockGroup::RunTop);
        wb.set_group_shown(DockGroup::RunTop, false);
        wb.toggle_group(DockGroup::RunTop);
        assert!(wb.is_active(Tab::Keyboard) && wb.is_open(Tab::Bitmap));
        wb.toggle_group(DockGroup::RunTop);
        wb.reset(Some(Stage::Run));
        assert!(wb.group_memory.is_empty() && !wb.is_open(Tab::Bitmap) && wb.is_active(Tab::Machine));
    }

    #[test]
    fn pop_out_floats_a_tab_and_never_the_primary() {
        let mut wb = Workbench::new();
        let body = Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(1000.0, 800.0));
        wb.pop_out(Tab::Machine, body);
        assert_eq!(wb.stage, Stage::Run);
        let path = wb.dock().find_tab(&Tab::Machine).unwrap();
        assert!(!path.surface.is_main());
        assert_eq!(leaf_of(&wb.run.dock, Tab::Pipeline), [Tab::Pipeline, Tab::Devices, Tab::Inspector]);
        wb.pop_out(Tab::Code, body);
        assert!(wb.dock().find_tab(&Tab::Code).unwrap().surface.is_main());
        // A floating tab is open, and normalisation leaves it there.
        wb.normalize_active();
        assert!(wb.is_open(Tab::Machine) && !wb.dock().find_tab(&Tab::Machine).unwrap().surface.is_main());
    }
}
