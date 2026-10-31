//! Dock layout tests: the per-stage docks, normalisation, stage-aware focus
//! and the per-tab chrome of the workbench (SS §5, PLAN §3 C6–C8).

use super::*;
use crate::panels::Chrome;
use crate::workbench::layout::{self, DockKind};
use crate::workbench::{DockGroup, LayoutMode, Stage, Workbench, drawer, viewer};
use egui_dock::DockState;

fn leaf_of(dock: &DockState<Tab>, tab: Tab) -> Vec<Tab> {
    let path = dock.find_tab(&tab).expect("tab open");
    dock.leaf(path.node_path()).unwrap().tabs.clone()
}

/// ToggleTab hides a tab, which stays hidden across frames (normalisation
/// never re-adds it); Focus and Reset layout show it again.
#[test]
fn view_commands_change_the_dock() {
    let mut h = Harness::new();
    h.app.shell.commands.push(Command::ToggleTab(Tab::Pipeline));
    h.frame();
    assert!(!h.app.workbench.is_open(Tab::Pipeline));
    h.act(Action::SwitchStage(Stage::Run));
    h.frames(2);
    assert!(!h.app.workbench.is_open(Tab::Pipeline), "still hidden while its stage is shown");
    h.app.shell.commands.push(Command::Act(Action::Focus(Tab::Pipeline)));
    h.frame();
    assert!(h.app.workbench.is_open(Tab::Pipeline) && h.app.workbench.is_active(Tab::Pipeline));
    h.app.shell.commands.push(Command::ToggleTab(Tab::Memory));
    h.frames(2);
    assert!(!h.app.workbench.is_open(Tab::Memory));
    h.app.shell.commands.push(Command::ResetLayout);
    h.frame();
    assert!(h.app.workbench.is_open(Tab::Memory));
    h.app.shell.commands.push(Command::ToggleGroup(crate::workbench::DockGroup::RunConsole));
    h.frames(2);
    assert!(!h.app.workbench.is_open(Tab::Console) && !h.app.workbench.is_open(Tab::Messages));
    h.app.shell.commands.push(Command::ToggleGroup(crate::workbench::DockGroup::RunConsole));
    h.frame();
    assert_eq!(leaf_of(h.app.workbench.dock(), Tab::Console), layout::RUN_CONSOLE.to_vec());
    h.app.actions.push(Action::ShowInMemory(0x1001_0000));
    h.app.actions.push(Action::ShowReference(RefTarget::Topic("getting-started".into())));
    h.app.actions.push(Action::GotoSource(SourceLoc::new(0, 3)));
    h.frame();
    assert!(h.app.shell.commands.is_empty() && h.app.actions.is_empty());
    assert_eq!(h.app.workbench.stage, Stage::Write);
    let path = h.app.workbench.dock().find_tab(&Tab::Reference).unwrap();
    let leaf = h.app.workbench.dock().leaf(path.node_path()).unwrap();
    assert_eq!(leaf.tabs()[leaf.active.0], Tab::Reference);
    assert!(h.app.workbench.is_active(Tab::Editor));
}

/// The Viewer lives in `workbench/viewer.rs`; every tab manages its own scrolling.
#[test]
fn panels_manage_their_own_scrolling() {
    let mut h = Harness::new();
    let mut t = TestCtx::new();
    let mut cx = t.cx();
    let viewer = Viewer::new(&mut h.app.panels, &mut cx);
    for tab in Tab::ALL {
        assert_eq!(viewer.scroll_bars(&tab), [false, false], "{tab:?}");
    }
}

/// Each stage shows the default tree of SS §5.3: its own tabs, each once.
#[test]
fn default_layouts_hold_their_stage_tabs_once() {
    let mut h = Harness::new();
    for stage in Stage::ALL {
        h.act(Action::SwitchStage(stage));
        h.frame();
        let wb = &h.app.workbench;
        let dock = wb.dock();
        let mut tabs: Vec<Tab> = dock.iter_all_tabs().map(|(_, t)| *t).collect();
        let mut expected = DockKind::of(stage).default_tabs();
        tabs.sort_by_key(|t| *t as usize);
        expected.sort_by_key(|t| *t as usize);
        assert_eq!(tabs, expected, "{stage:?}");
        for tab in Tab::ALL {
            assert_eq!(wb.is_open(tab), !tab.is_optional(), "{tab:?}");
            if tab.stage() != stage {
                assert!(!wb.is_active(tab), "{tab:?} is not drawn in {stage:?}");
            }
        }
        let primary = layout::primary(stage);
        assert_eq!(leaf_of(dock, primary), vec![primary]);
        for (_, leaf) in dock.iter_leaves() {
            assert_eq!(leaf.tab_bar_hidden, leaf.tabs.contains(&primary), "only the main view hides its bar");
            assert!(wb.is_active(leaf.tabs[0]), "the first tab of every leaf is in front");
        }
        let rect = |tab: Tab| {
            let path = dock.find_tab(&tab).unwrap();
            dock.leaf(path.node_path()).unwrap().rect
        };
        match stage {
            Stage::Write => assert_eq!(leaf_of(dock, Tab::Outline), layout::WRITE_SIDE.to_vec()),
            Stage::Assemble => assert_eq!(leaf_of(dock, Tab::Encoding), layout::ASSEMBLE_SIDE.to_vec()),
            Stage::Run => {
                assert_eq!(leaf_of(dock, Tab::Inspector), layout::RUN_TOP.to_vec());
                assert_eq!(leaf_of(dock, Tab::Variables), layout::RUN_BOTTOM.to_vec());
                assert_eq!(leaf_of(dock, Tab::Messages), layout::RUN_CONSOLE.to_vec());
                assert!(rect(Tab::Machine).bottom() < rect(Tab::Registers).top(), "top dock above the bottom dock");
                assert!(rect(Tab::Code).bottom() < rect(Tab::Console).top(), "console below the code");
                assert!(rect(Tab::Console).right() < rect(Tab::Registers).left());
                assert!(rect(Tab::Machine).height() < rect(Tab::Registers).height(), "330 over 402");
            }
        }
        // The side dock sits right of the main view, a gap apart.
        let side = dock.iter_leaves().map(|(_, l)| l.rect).max_by(|a, b| a.right().total_cmp(&b.right())).unwrap();
        let gap = side.left() - rect(primary).right();
        assert!((gap - LayoutMode::Wide.gap()).abs() <= 1.0, "{stage:?}: gap {gap}");
    }
    let compact = &h.app.workbench.run_compact.dock;
    let leaves: Vec<Vec<Tab>> = compact.iter_leaves().map(|(_, l)| l.tabs.clone()).collect();
    assert_eq!(leaves, vec![vec![Tab::Code], layout::RUN_MERGED.to_vec()]);
}

/// A tab dropped into a main view's leaf goes back to its home group; the
/// main views never float and only optional tabs have a ×.
#[test]
fn primary_leaf_rejects_other_tabs() {
    let mut h = Harness::new();
    h.frame();
    let dock = h.app.workbench.dock_mut();
    let path = dock.find_tab(&Tab::Outline).unwrap();
    let tab = dock.remove_tab(path).unwrap();
    let editor = dock.find_tab(&Tab::Editor).unwrap();
    dock.leaf_mut(editor.node_path()).unwrap().append_tab(tab);
    h.frame();
    let dock = h.app.workbench.dock();
    assert_eq!(leaf_of(dock, Tab::Editor), vec![Tab::Editor]);
    let editor = dock.find_tab(&Tab::Editor).unwrap();
    assert!(dock.leaf(editor.node_path()).unwrap().tab_bar_hidden);
    assert_eq!(leaf_of(dock, Tab::Outline), layout::WRITE_SIDE.to_vec(), "home, in its place");
    assert!(h.app.workbench.is_active(Tab::Editor) && h.app.workbench.is_active(Tab::Outline));
    // A side leaf that lost its tab bar gets it back.
    let reference = h.app.workbench.dock().find_tab(&Tab::Reference).unwrap();
    h.app.workbench.dock_mut().leaf_mut(reference.node_path()).unwrap().tab_bar_hidden = true;
    h.frame();
    assert!(!h.app.workbench.dock().leaf(reference.node_path()).unwrap().tab_bar_hidden);

    let mut t = TestCtx::new();
    let mut cx = t.cx();
    let viewer = Viewer::new(&mut h.app.panels, &mut cx);
    for mut tab in Tab::ALL {
        assert_eq!(viewer.allowed_in_windows(&mut tab), !tab.is_primary(), "{tab:?}");
        assert_eq!(viewer.is_closeable(&tab), tab.is_optional(), "{tab:?}: docked tabs have no ×");
    }
}

/// Focus shows a tab's alias in the current stage, else switches to its home stage.
#[test]
fn focus_uses_aliases() {
    let mut wb = Workbench::new();
    let in_place = [
        (Stage::Assemble, Tab::Inspector, Tab::Encoding),
        (Stage::Run, Tab::Encoding, Tab::Inspector),
        (Stage::Assemble, Tab::Variables, Tab::Symbols),
        (Stage::Run, Tab::Symbols, Tab::Variables),
        (Stage::Run, Tab::TextSegment, Tab::Code),
        (Stage::Assemble, Tab::Code, Tab::TextSegment),
        (Stage::Write, Tab::Report, Tab::Problems),
        (Stage::Assemble, Tab::Problems, Tab::Report),
    ];
    for (stage, asked, shown) in in_place {
        wb.switch(stage);
        wb.focus(asked);
        assert_eq!(wb.stage, stage, "{asked:?} in {stage:?}");
        assert!(wb.is_active(shown), "{asked:?} in {stage:?} shows {shown:?}");
    }
    let elsewhere = [
        (Stage::Write, Tab::Inspector, Stage::Run),
        (Stage::Write, Tab::Code, Stage::Run),
        (Stage::Run, Tab::Report, Stage::Assemble),
        (Stage::Assemble, Tab::Pipeline, Stage::Run),
        (Stage::Run, Tab::Editor, Stage::Write),
    ];
    for (stage, tab, home) in elsewhere {
        wb.switch(stage);
        wb.focus(tab);
        assert_eq!(wb.stage, home, "{tab:?} from {stage:?}");
        assert!(wb.is_active(tab));
    }
    // Through the shell: Show in text in Run stays in Run on the Code view.
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::SwitchStage(Stage::Run));
    h.act(Action::ShowInText(0x0040_0004));
    assert_eq!(h.app.workbench.stage, Stage::Run);
    assert!(h.app.workbench.is_active(Tab::Code));
}

/// A hidden tab stays hidden through stage switches and normalisation, and
/// comes back in its place without a stage switch when toggled again.
#[test]
fn toggle_tab_survives_normalisation() {
    let mut h = Harness::new();
    h.act(Action::SwitchStage(Stage::Run));
    for tab in [Tab::Pipeline, Tab::Memory] {
        h.app.shell.commands.push(Command::ToggleTab(tab));
    }
    h.frames(3);
    assert_eq!(h.app.workbench.run.hidden_tabs, vec![Tab::Pipeline, Tab::Memory]);
    h.act(Action::SwitchStage(Stage::Write));
    h.act(Action::SwitchStage(Stage::Run));
    h.frames(2);
    assert!(!h.app.workbench.is_open(Tab::Pipeline) && !h.app.workbench.is_open(Tab::Memory));
    h.act(Action::SwitchStage(Stage::Write));
    h.app.shell.commands.push(Command::ToggleTab(Tab::Pipeline));
    h.frames(2);
    assert_eq!(h.app.workbench.stage, Stage::Write, "toggling never switches the stage");
    assert_eq!(leaf_of(&h.app.workbench.run.dock, Tab::Pipeline), layout::RUN_TOP.to_vec());
    h.app.actions.push(Action::Focus(Tab::Memory));
    h.frames(2);
    assert_eq!(h.app.workbench.stage, Stage::Run);
    assert!(h.app.workbench.is_active(Tab::Memory) && h.app.workbench.run.hidden_tabs.is_empty());
    assert_eq!(
        leaf_of(h.app.workbench.dock(), Tab::Memory),
        vec![Tab::Registers, Tab::Fpu, Tab::Cp0, Tab::Memory, Tab::Stack, Tab::Variables]
    );
}

/// Draw two frames of a dock with the workbench viewer; returns the chrome
/// each tab saw while it was drawn in the last one.
fn chrome_seen(dock: &mut DockState<Tab>, kind: DockKind, size: Vec2) -> Vec<(Tab, Chrome)> {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    let mut panels = Panels::new();
    let mut t = TestCtx::new();
    let mut seen = Vec::new();
    for _ in 0..2 {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            let p = crate::theme::palette(ui);
            let style = viewer::dock_style(ui.style(), &p, &crate::wb::metrics::metrics(ui), LayoutMode::Wide);
            let body = ui.available_rect_before_wrap();
            let mut viewer = Viewer::new(&mut panels, &mut cx).for_dock(dock, ui);
            viewer::dock_area(dock, kind, style, body).show_inside(ui, &mut viewer);
            seen = std::mem::take(&mut viewer.chrome_seen);
            drop(viewer);
            assert!(!cx.chrome.accessory_hidden && cx.chrome.bottom_inset == 0.0, "reset after every tab");
        });
        out.textures_delta.clear();
    }
    seen
}

/// The accessory slot is measured per leaf: a crowded bar hides it, a wide
/// one keeps it, and a main view (no tab bar) has none.
#[test]
fn accessory_hidden_is_per_leaf() {
    let kind = DockKind::of(Stage::Run);
    let body = layout::reference_body(Stage::Run, LayoutMode::Wide);
    let hidden_in =
        |seen: &[(Tab, Chrome)], tab: Tab| seen.iter().find(|(t, _)| *t == tab).map(|(_, c)| c.accessory_hidden);
    let mut dock = layout::default_dock(kind, body, LayoutMode::Wide);
    let seen = chrome_seen(&mut dock, kind, body);
    assert_eq!(seen.len(), 4, "one active tab per leaf: {seen:?}");
    assert_eq!(hidden_in(&seen, Tab::Code), Some(true), "no tab bar");
    for tab in [Tab::Console, Tab::Machine, Tab::Registers] {
        assert_eq!(hidden_in(&seen, tab), Some(false), "{tab:?}");
    }
    // In a narrow window the six-tab bottom dock has no room left; the console keeps its slot.
    let mut dock = layout::default_dock(kind, body, LayoutMode::Wide);
    let seen = chrome_seen(&mut dock, kind, egui::vec2(900.0, 748.0));
    assert_eq!(hidden_in(&seen, Tab::Registers), Some(true));
    assert_eq!(hidden_in(&seen, Tab::Console), Some(false));
}

/// Run `n` frames in a `size` window.
fn frames_at(h: &mut Harness, size: Vec2, n: usize) {
    for _ in 0..n {
        h.frame_with(Vec::new(), |i| i.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size)));
    }
}

/// Run one frame in a `size` window with these events.
fn events_at(h: &mut Harness, size: Vec2, events: Vec<egui::Event>) {
    h.frame_with(events, |i| i.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size)));
}

/// A primary-button press or release at `pos`.
fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }
}

/// A click at `pos` (move, press and release in one frame).
fn click(pos: Pos2) -> Vec<egui::Event> {
    vec![egui::Event::PointerMoved(pos), button(pos, true), button(pos, false)]
}

/// The rect of the leaf that holds `tab` in the dock shown.
fn leaf_rect(h: &Harness, tab: Tab) -> Rect {
    let dock = h.app.workbench.dock();
    let path = dock.find_tab(&tab).unwrap_or_else(|| panic!("{tab:?} is open"));
    dock.leaf(path.node_path()).unwrap().rect
}

const WIDE: Vec2 = Vec2::new(1440.0, 900.0);
const MEDIUM: Vec2 = Vec2::new(1280.0, 800.0);
const COMPACT: Vec2 = Vec2::new(1024.0, 768.0);

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1.0
}

/// The px targets of SS §5.3 / §11.1 at the boards' window sizes: 1440 × 900
/// gives the Run side 560, top 330 and console 196; 1280 × 800 gives
/// 480 / 256 / 168; Write and Assemble keep their side docks too.
#[test]
fn px_anchoring_matches_board() {
    let mut h = Harness::with_source(PROGRAM);
    for (size, side, top, console, write, assemble) in
        [(WIDE, 560.0, 330.0, 196.0, 480.0, 500.0), (MEDIUM, 480.0, 256.0, 168.0, 480.0, 480.0)]
    {
        h.app.workbench.switch(Stage::Run);
        frames_at(&mut h, size, 2);
        let (machine, code) = (leaf_rect(&h, Tab::Machine), leaf_rect(&h, Tab::Code));
        assert!(near(machine.width(), side), "{size:?}: side {}", machine.width());
        assert!(near(machine.height(), top), "{size:?}: top {}", machine.height());
        assert!(near(leaf_rect(&h, Tab::Console).height(), console), "{size:?}: console");
        assert!(near(leaf_rect(&h, Tab::Registers).bottom(), leaf_rect(&h, Tab::Console).bottom()));
        let gap = LayoutMode::of(size.x).gap();
        assert!(near(machine.left() - code.right(), gap), "{size:?}: gap {}", machine.left() - code.right());
        h.app.workbench.switch(Stage::Write);
        frames_at(&mut h, size, 2);
        assert!(near(leaf_rect(&h, Tab::Reference).width(), write), "{size:?}: Write side");
        h.app.workbench.switch(Stage::Assemble);
        frames_at(&mut h, size, 2);
        assert!(near(leaf_rect(&h, Tab::Report).width(), assemble), "{size:?}: Assemble side");
    }
    // The side docks keep their px when the window grows (fractions would grow them).
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, Vec2::new(1900.0, 1000.0), 2);
    assert!(near(leaf_rect(&h, Tab::Machine).width(), 560.0));
    assert!(near(leaf_rect(&h, Tab::Machine).height(), 330.0));
    // Compact: the merged 400 px dock; Write and Assemble 400 too.
    frames_at(&mut h, COMPACT, 2);
    assert!(near(leaf_rect(&h, Tab::Registers).width(), 400.0));
    h.app.workbench.switch(Stage::Write);
    frames_at(&mut h, COMPACT, 2);
    assert!(near(leaf_rect(&h, Tab::Reference).width(), 400.0));
    // At the 960 × 600 minimum window the side dock keeps its 380 minimum and the main view gives way.
    frames_at(&mut h, Vec2::new(960.0, 600.0), 2);
    assert!(near(leaf_rect(&h, Tab::Reference).width(), layout::SIDE_MIN), "{:?}", leaf_rect(&h, Tab::Reference));
    assert!(h.app.workbench.stage == Stage::Write && !h.app.workbench.write.user_sized);
}

/// A dragged gap marks its dock `user_sized`: anchoring stops (the docks keep
/// their share of the window) and the flag survives a restart; a double-click
/// on a gap and Reset layout bring the px targets back.
#[test]
fn dragging_a_gap_marks_user_sized() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, WIDE, 2);
    assert!(!h.app.workbench.run.user_sized);
    let gap = Pos2::new(leaf_rect(&h, Tab::Machine).left() - 8.0, 200.0);
    events_at(&mut h, WIDE, vec![egui::Event::PointerMoved(gap), button(gap, true)]);
    for dx in [-20.0, -40.0, -60.0] {
        events_at(&mut h, WIDE, vec![egui::Event::PointerMoved(gap + Vec2::new(dx, 0.0))]);
    }
    events_at(&mut h, WIDE, vec![button(gap + Vec2::new(-60.0, 0.0), false)]);
    frames_at(&mut h, WIDE, 2);
    assert!(h.app.workbench.run.user_sized, "the drag marks the Run dock");
    assert!(!h.app.workbench.write.user_sized && !h.app.workbench.assemble.user_sized, "only that dock");
    let dragged = leaf_rect(&h, Tab::Machine).width();
    assert!(dragged > 600.0, "the side dock grew: {dragged}");
    // No anchoring: the dock keeps its share as the window grows.
    frames_at(&mut h, Vec2::new(1700.0, 900.0), 2);
    assert!(leaf_rect(&h, Tab::Machine).width() > dragged + 50.0);
    // It survives a restart.
    let mut storage = MemStorage::default();
    persist::save_workbench(&mut storage, &h.app.workbench);
    let (loaded, notes) = persist::load_workbench(Some(&storage));
    assert!(notes.is_empty() && loaded.run.user_sized && !loaded.write.user_sized);
    // A double-click on the gap restores the px targets of that dock.
    frames_at(&mut h, WIDE, 2);
    let gap = Pos2::new(leaf_rect(&h, Tab::Machine).left() - 8.0, 200.0);
    for _ in 0..2 {
        events_at(&mut h, WIDE, click(gap));
    }
    frames_at(&mut h, WIDE, 3);
    assert!(!h.app.workbench.run.user_sized, "double-click resets the sizes");
    assert!(near(leaf_rect(&h, Tab::Machine).width(), 560.0), "{}", leaf_rect(&h, Tab::Machine).width());
    // Reset layout clears it everywhere.
    h.app.workbench.run.user_sized = true;
    h.app.workbench.write.user_sized = true;
    h.app.shell.commands.push(Command::ResetLayout);
    frames_at(&mut h, WIDE, 2);
    assert!(!h.app.workbench.run.user_sized && !h.app.workbench.write.user_sized);
    assert!(near(leaf_rect(&h, Tab::Machine).width(), 560.0));
}

/// The minimums of SS §5.3 hold for a sized dock too: a side dock dragged
/// over the main view stops at 540 px of main view.
#[test]
fn sized_docks_keep_the_minimums() {
    let mut h = Harness::with_source(PROGRAM);
    frames_at(&mut h, WIDE, 2);
    let editor = h.app.workbench.dock().find_tab(&Tab::Editor).unwrap();
    let parent = editor.node_path().node.parent().unwrap();
    if let egui_dock::Node::Horizontal(split) = &mut h.app.workbench.write.dock.main_surface_mut()[parent] {
        split.fraction = 0.2;
    }
    h.app.workbench.write.user_sized = true;
    frames_at(&mut h, WIDE, 2);
    assert!(near(leaf_rect(&h, Tab::Editor).width(), layout::PRIMARY_MIN), "{:?}", leaf_rect(&h, Tab::Editor));
    assert!(h.app.workbench.write.user_sized, "the clamp is not a drag");
}

#[derive(Default)]
struct MemStorage(std::collections::HashMap<String, String>);

impl eframe::Storage for MemStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

/// View ▸ Machine dock / Registers dock / Console rebuild their leaf where it
/// was designed, at its px size.
#[test]
fn toggle_group_restores_position() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, WIDE, 2);
    let before = [Tab::Machine, Tab::Registers, Tab::Console].map(|t| leaf_rect(&h, t));
    for group in [DockGroup::RunTop, DockGroup::RunConsole, DockGroup::RunBottom] {
        h.app.shell.commands.push(Command::ToggleGroup(group));
        frames_at(&mut h, WIDE, 2);
    }
    assert_eq!(h.app.workbench.dock().iter_all_tabs().count(), 1, "only the Code view is left");
    for group in [DockGroup::RunConsole, DockGroup::RunBottom, DockGroup::RunTop] {
        h.app.shell.commands.push(Command::ToggleGroup(group));
        frames_at(&mut h, WIDE, 2);
    }
    let after = [Tab::Machine, Tab::Registers, Tab::Console].map(|t| leaf_rect(&h, t));
    for (a, b) in before.iter().zip(&after) {
        assert!(near(a.left(), b.left()) && near(a.top(), b.top()), "{a:?} vs {b:?}");
        assert!(near(a.width(), b.width()) && near(a.height(), b.height()), "{a:?} vs {b:?}");
    }
    assert!(!h.app.workbench.run.user_sized);
}

/// Below 1100 points the Run stage shows its merged Compact dock (Console and
/// Messages live in the drawer); above it the Wide tree again.
#[test]
fn compact_tree_switches_with_the_mode() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, COMPACT, 2);
    assert_eq!(h.app.workbench.mode, LayoutMode::Compact);
    assert!(h.app.workbench.active_kind().compact);
    let leaves: Vec<Vec<Tab>> = h.app.workbench.dock().iter_leaves().map(|(_, l)| l.tabs.clone()).collect();
    assert_eq!(leaves, vec![vec![Tab::Code], layout::RUN_MERGED.to_vec()]);
    assert!(h.app.workbench.dock().find_tab(&Tab::Console).is_none());
    assert!(h.app.workbench.is_open(Tab::Console), "in the drawer");
    // A change to the merged dock stays with it; the Wide tree comes back above 1100.
    h.app.actions.push(Action::Focus(Tab::Stack));
    frames_at(&mut h, COMPACT, 2);
    assert!(h.app.workbench.is_active(Tab::Stack));
    frames_at(&mut h, WIDE, 2);
    assert!(!h.app.workbench.active_kind().compact);
    assert_eq!(leaf_of(h.app.workbench.dock(), Tab::Console), layout::RUN_CONSOLE.to_vec());
    frames_at(&mut h, COMPACT, 2);
    assert!(h.app.workbench.is_active(Tab::Stack), "the merged dock kept its front tab");
    // Write and Assemble keep their trees in every mode.
    for stage in [Stage::Write, Stage::Assemble] {
        h.app.workbench.switch(stage);
        frames_at(&mut h, COMPACT, 2);
        assert!(!h.app.workbench.active_kind().compact);
        assert_eq!(h.app.workbench.dock().iter_all_tabs().count(), DockKind::of(stage).default_tabs().len());
    }
}

/// Focusing the console tabs in the Compact layout opens the drawer on them;
/// Esc and a click on the code close it, a click on the bar opens it, and
/// View ▸ Console hides the drawer until the console is focused again.
#[test]
fn compact_console_focus_opens_drawer() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, COMPACT, 2);
    assert!(!h.app.workbench.drawer_open && h.app.workbench.has_drawer());
    h.app.actions.push(Action::Focus(Tab::Messages));
    frames_at(&mut h, COMPACT, 1);
    assert!(h.app.workbench.drawer_open && h.app.workbench.drawer_tab == Tab::Messages);
    assert!(h.app.workbench.is_active(Tab::Messages) && !h.app.workbench.is_active(Tab::Console));
    h.app.actions.push(Action::Focus(Tab::Console));
    frames_at(&mut h, COMPACT, 1);
    assert!(h.app.workbench.is_active(Tab::Console));
    events_at(&mut h, COMPACT, vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(!h.app.workbench.drawer_open, "Esc closes the drawer");
    // From another stage, the console tabs switch to Run and open the drawer.
    h.app.workbench.switch(Stage::Write);
    h.app.actions.push(Action::Focus(Tab::Console));
    frames_at(&mut h, COMPACT, 2);
    assert_eq!(h.app.workbench.stage, Stage::Run);
    assert!(h.app.workbench.drawer_open);
    // A click on the code closes it.
    let code = leaf_rect(&h, Tab::Code);
    events_at(&mut h, COMPACT, click(Pos2::new(code.center().x, code.top() + 60.0)));
    assert!(!h.app.workbench.drawer_open, "a click on the code closes it");
    // A click on the closed bar opens it again.
    frames_at(&mut h, COMPACT, 1);
    events_at(&mut h, COMPACT, click(Pos2::new(code.left() + 40.0, code.bottom() - 20.0)));
    frames_at(&mut h, COMPACT, 1);
    assert!(h.app.workbench.drawer_open && h.app.workbench.drawer_tab == Tab::Console, "the bar opens it");
    // Hiding the console group hides the drawer; focusing the console shows it again.
    h.app.shell.commands.push(Command::ToggleGroup(DockGroup::RunConsole));
    frames_at(&mut h, COMPACT, 1);
    assert!(!h.app.workbench.has_drawer() && !h.app.workbench.is_open(Tab::Console));
    h.app.actions.push(Action::Focus(Tab::Console));
    frames_at(&mut h, COMPACT, 1);
    assert!(h.app.workbench.has_drawer() && h.app.workbench.is_active(Tab::Console));
}

/// The Code leaf spans the column, the drawer bar sits at its bottom and the
/// open drawer covers 60 % of it (board SysNarrow1024).
#[test]
fn compact_code_view_reserves_the_drawer() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, COMPACT, 2);
    let m = crate::wb::metrics::metrics_ctx(&h.ctx);
    let code = leaf_rect(&h, Tab::Code);
    let merged = leaf_rect(&h, Tab::Registers);
    assert!(near(code.bottom(), merged.bottom()), "the Code leaf spans the column");
    let (bar, open) = drawer::rects(code, m.drawer_h, m.s);
    assert!(near(bar.height(), 40.0) && near(bar.bottom(), code.bottom()));
    assert!(near(open.height(), (code.height() * drawer::OPEN_SHARE).max(drawer::OPEN_MIN_H)));
}

/// In the Compact layout the drawer opens by itself when a console read
/// starts waiting.
#[test]
fn drawer_opens_when_input_waits() {
    const READ: &str = "main:   li $v0, 5\n        syscall\n        li $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(READ);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, COMPACT, 2);
    assert!(!h.app.workbench.drawer_open);
    h.app.actions.push(Action::Run);
    frames_at(&mut h, COMPACT, 4);
    assert!(h.app.machine.pending_request().is_some_and(|r| r.is_console()), "the program waits for input");
    assert!(h.app.workbench.drawer_open && h.app.workbench.drawer_tab == Tab::Console);
    // Closed while it waits, it stays closed (only a new read opens it again).
    h.app.workbench.drawer_open = false;
    frames_at(&mut h, COMPACT, 2);
    assert!(!h.app.workbench.drawer_open);
    // The Workbench sees the edge itself, and only in the Compact layout.
    let mut wb = Workbench::new();
    wb.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(992.0, 640.0)), LayoutMode::Compact);
    wb.set_input_waiting(true);
    assert!(wb.drawer_open);
    let mut wide = Workbench::new();
    wide.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(1400.0, 748.0)), LayoutMode::Wide);
    wide.set_input_waiting(true);
    assert!(!wide.drawer_open, "no drawer in the Wide layout");
    // A read that waits while the window narrows to Compact opens it too.
    wide.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(992.0, 640.0)), LayoutMode::Compact);
    assert!(wide.drawer_open && wide.drawer_tab == Tab::Console, "narrowing while a read waits");
    wide.drawer_open = false;
    wide.set_input_waiting(true);
    wide.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(992.0, 640.0)), LayoutMode::Compact);
    assert!(!wide.drawer_open, "closed again, it stays closed while the same read waits");
}

/// Pop out floats a tab at 70 % of the body; closing its window docks it
/// again in its home group, in its place.
#[test]
fn pop_out_redocks_on_close() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::PopOut(Tab::Pipeline));
    frames_at(&mut h, WIDE, 2);
    assert_eq!(h.app.workbench.stage, Stage::Run);
    let dock = h.app.workbench.dock();
    let path = dock.find_tab(&Tab::Pipeline).unwrap();
    assert!(!path.surface.is_main(), "floating");
    let window = dock.iter_leaves().find(|(p, _)| !p.surface.is_main()).map(|(_, l)| l.rect).unwrap();
    let body = h.app.shell.workspace;
    assert!((window.width() - body.width() * 0.7).abs() < 40.0, "{window:?} in {body:?}");
    // The viewer reports a floating tab closed with its ×; a docked optional tab just closes.
    let mut t = TestCtx::new();
    let mut cx = t.cx();
    let ctx = egui::Context::default();
    let mut closed = Vec::new();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let mut viewer = Viewer::new(&mut h.app.panels, &mut cx).for_dock(h.app.workbench.dock(), ui);
        assert!(viewer.is_closeable(&Tab::Pipeline));
        let _ = viewer.on_close(&mut Tab::Pipeline);
        let _ = viewer.on_close(&mut Tab::Bitmap);
        closed = viewer.take_closed();
    });
    out.textures_delta.clear();
    assert_eq!(closed, vec![Tab::Pipeline]);
    // egui_dock removes the closed tab (and its empty window); the workbench docks it again.
    let dock = h.app.workbench.dock_mut();
    let path = dock.find_tab(&Tab::Pipeline).unwrap();
    dock.remove_tab(path);
    h.app.workbench.redock(&closed);
    frames_at(&mut h, WIDE, 2);
    let path = h.app.workbench.dock().find_tab(&Tab::Pipeline).unwrap();
    assert!(path.surface.is_main());
    assert_eq!(leaf_of(h.app.workbench.dock(), Tab::Pipeline), layout::RUN_TOP.to_vec());
    assert!(h.app.workbench.is_active(Tab::Pipeline));
}

/// The Wide and Compact Run trees are separate docks with their own DockArea ids.
#[test]
fn run_and_compact_trees_use_distinct_ids() {
    let ids: Vec<egui::Id> =
        [DockKind::of(Stage::Write), DockKind::of(Stage::Assemble), DockKind::of(Stage::Run), DockKind::RUN_COMPACT]
            .into_iter()
            .map(viewer::dock_id)
            .collect();
    for (i, a) in ids.iter().enumerate() {
        assert!(ids[i + 1..].iter().all(|b| b != a));
    }
    assert_eq!(viewer::dock_id(DockKind::RUN_COMPACT), egui::Id::new(("wb-dock", Stage::Run, true)));
    let mut wb = Workbench::new();
    assert!(wb.run.dock.find_tab(&Tab::Console).is_some());
    assert!(wb.run_compact.dock.find_tab(&Tab::Console).is_none(), "the console lives in the drawer");
    wb.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(990.0, 600.0)), LayoutMode::Compact);
    wb.switch(Stage::Run);
    assert!(wb.active_kind().compact);
    assert!(wb.dock().find_tab(&Tab::Console).is_none());
}

/// Down to the 960 × 600 minimum window every stage draws its tree with room
/// for every leaf (the merged Compact dock for Run below 1100 points).
#[test]
fn stages_draw_their_trees_at_narrow_widths() {
    let mut h = Harness::with_source(PROGRAM);
    for size in [MEDIUM, COMPACT, Vec2::new(960.0, 600.0)] {
        for stage in Stage::ALL {
            h.app.workbench.switch(stage);
            frames_at(&mut h, size, 2);
            let kind = h.app.workbench.active_kind();
            assert_eq!(kind.compact, stage == Stage::Run && size.x < 1100.0);
            let dock = h.app.workbench.dock();
            assert_eq!(dock.iter_all_tabs().count(), kind.default_tabs().len(), "{stage:?} at {size:?}");
            for (_, leaf) in dock.iter_leaves() {
                assert!(leaf.rect.width() >= 100.0 && leaf.rect.height() >= 60.0, "{stage:?} at {size:?}: {leaf:?}");
                assert!(leaf.rect.right() <= size.x + 0.5, "{stage:?} at {size:?}: inside the window");
            }
        }
    }
}

/// The merged leaf's bar shows whole tabs and scrolls so the front tab stays
/// whole; More ▾'s caption names the tabs it holds.
#[test]
fn more_menu_brings_a_merged_tab_to_the_front() {
    let geometry = viewer::BarGeometry {
        tabs: vec![
            (Tab::Registers, 0.0, 90.0),
            (Tab::Machine, 94.0, 80.0),
            (Tab::Memory, 178.0, 80.0),
            (Tab::Stack, 262.0, 60.0),
        ],
        view: 260.0,
    };
    let tabs = [Tab::Registers, Tab::Machine, Tab::Memory, Tab::Stack];
    assert_eq!(geometry.scroll_for(&tabs, 0), Some(0.0));
    assert_eq!(geometry.scroll_for(&tabs, 2), Some(0.0), "Memory fits from the first tab");
    assert_eq!(geometry.scroll_for(&tabs, 3), Some(-94.0), "Stack needs the bar to start at Machine");
    assert_eq!(geometry.scroll_for(&tabs[..3], 0), None, "another bar");
    assert_eq!(
        viewer::merged_caption(&[Tab::Pipeline, Tab::Devices, Tab::Inspector, Tab::Fpu, Tab::Cp0, Tab::Variables]),
        "More ▾ holds Pipeline, Devices, Inspector, FPU, CP0 and Variables. Tabs can still be dragged out into \
         their own window."
    );
    assert_eq!(viewer::merged_caption(&[]), viewer::CAPTION_DRAG);
    // Through the app: the last merged tab comes to the front, whole.
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, COMPACT, 2);
    h.app.actions.push(Action::Focus(Tab::Variables));
    frames_at(&mut h, COMPACT, 3);
    assert!(h.app.workbench.is_active(Tab::Variables));
    let dock = h.app.workbench.dock();
    let path = dock.find_tab(&Tab::Variables).unwrap();
    assert!(dock.leaf(path.node_path()).unwrap().scroll < 0.0, "scrolled to the front tab");
}

/// The drawer, More ▾, the Machine strip and the caption are readable in
/// Light, Dark and Phosphor (PLAN §0 rule 12).
#[test]
fn compact_chrome_is_readable_in_every_theme() {
    use crate::panels::testing::audit::{AuditOptions, audit, describe};
    use crate::settings::ThemeChoice;
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = Harness::with_source(PROGRAM);
        h.app.settings.set_theme_choice(theme);
        h.app.actions.push(Action::Assemble);
        frames_at(&mut h, COMPACT, 2);
        h.app.workbench.switch(Stage::Run);
        frames_at(&mut h, COMPACT, 3);
        for open in [false, true] {
            h.app.workbench.drawer_open = open;
            frames_at(&mut h, COMPACT, 1);
            h.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, COMPACT)),
                time: Some(h.time),
                ..Default::default()
            };
            let (app, frame) = (&mut h.app, &mut h.frame);
            let mut out = h.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
            out.textures_delta.clear();
            let code = leaf_rect(&h, Tab::Code);
            let merged = leaf_rect(&h, Tab::Registers);
            let m = crate::wb::metrics::metrics_ctx(&h.ctx);
            let (bar, drawer) = drawer::rects(code, m.drawer_h, m.s);
            let mine = [
                if open { drawer } else { bar },
                Rect::from_min_max(merged.min, Pos2::new(merged.right(), merged.top() + m.tab_bar_h + 70.0)),
                Rect::from_min_max(Pos2::new(merged.left(), merged.bottom() - 50.0), merged.max),
            ];
            let problems: Vec<String> = audit(&h.ctx, &out, &AuditOptions::default())
                .iter()
                .filter(|p| mine.iter().any(|r| r.intersects(p.rect)))
                .map(describe)
                .collect();
            assert!(problems.is_empty(), "{theme:?}, drawer open {open}:\n{}", problems.join("\n"));
        }
    }
}

/// Reset layout and its Undo put back fractions that are not a drag: the
/// docks stay anchored at every window size.
#[test]
fn reset_layout_is_not_a_drag() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, MEDIUM, 2);
    h.app.shell.commands.push(Command::ResetLayout);
    frames_at(&mut h, MEDIUM, 3);
    assert!(!h.app.workbench.run.user_sized, "the reset is not a drag");
    assert!(near(leaf_rect(&h, Tab::Machine).width(), 480.0), "{}", leaf_rect(&h, Tab::Machine).width());
    let snapshot = h.app.workbench.snapshot();
    h.app.workbench.reset(None);
    frames_at(&mut h, COMPACT, 2);
    h.app.workbench.restore(snapshot);
    frames_at(&mut h, MEDIUM, 3);
    assert!(!h.app.workbench.run.user_sized, "restoring is not a drag");
    assert!(near(leaf_rect(&h, Tab::Machine).height(), 256.0), "{}", leaf_rect(&h, Tab::Machine).height());
}

/// A click on a tab-bar accessory reaches it through the dock's tab bar:
/// "Machine stage ⤢" pops the Machine tab out.
#[test]
fn accessory_clicks_reach_the_panel() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.workbench.switch(Stage::Run);
    frames_at(&mut h, WIDE, 2);
    let machine = leaf_rect(&h, Tab::Machine);
    let at = Pos2::new(machine.right() - 50.0, machine.top() + 20.0);
    events_at(&mut h, WIDE, click(at));
    frames_at(&mut h, WIDE, 2);
    let path = h.app.workbench.dock().find_tab(&Tab::Machine).expect("Machine is open");
    assert!(!path.surface.is_main(), "the accessory popped Machine out");
}

/// Tabs that do not fit their bar with the boards' spacing sit closer
/// together, so the last one keeps its padding from the border (PLAN R58):
/// the Assemble side dock at 1024 px; at 1440 px every bar has room.
#[test]
fn crowded_tab_bars_drop_the_spacing() {
    assert!(viewer::fits(&[100.0, 100.0], 204.0, 4.0));
    assert!(!viewer::fits(&[100.0, 100.0], 203.0, 4.0));
    assert!(viewer::fits(&[], 0.0, 4.0));
    let mut h = Harness::with_source(PROGRAM);
    h.app.actions.push(Action::Assemble);
    frames_at(&mut h, COMPACT, 3);
    assert_eq!(h.app.workbench.stage, Stage::Assemble);
    assert!(h.app.workbench.is_tight(Tab::Encoding) && h.app.workbench.is_tight(Tab::Report));
    frames_at(&mut h, WIDE, 3);
    assert!(!h.app.workbench.is_tight(Tab::Encoding));
    h.app.workbench.switch(Stage::Write);
    frames_at(&mut h, COMPACT, 3);
    assert!(!h.app.workbench.is_tight(Tab::Reference), "the Write side dock fits");
}
