//! Dock layout tests: the per-stage docks, normalisation, stage-aware focus
//! and the per-tab chrome of the workbench (SS §5, PLAN §3 C6–C8).

use super::*;
use crate::panels::Chrome;
use crate::workbench::layout::{self, DockKind};
use crate::workbench::{COMPACT_RUN_DOCK, LayoutMode, Stage, Workbench, viewer};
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
    // Until WORKBENCH (wave 7) every width draws the Wide trees.
    wb.prepare(Rect::from_min_size(Pos2::ZERO, Vec2::new(990.0, 600.0)), LayoutMode::Compact);
    wb.switch(Stage::Run);
    assert_eq!(wb.active_kind().compact, COMPACT_RUN_DOCK);
    assert!(wb.dock().find_tab(&Tab::Console).is_some() || COMPACT_RUN_DOCK);
}

/// Until WORKBENCH (wave 7) every width draws the Wide trees; down to the
/// 960 × 600 minimum window every leaf still gets room.
#[test]
fn stages_draw_their_trees_at_narrow_widths() {
    let mut h = Harness::with_source(PROGRAM);
    for size in [Vec2::new(1280.0, 800.0), Vec2::new(1024.0, 768.0), Vec2::new(960.0, 600.0)] {
        for stage in Stage::ALL {
            h.act(Action::SwitchStage(stage));
            for _ in 0..2 {
                h.frame_with(Vec::new(), |i| i.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, size)));
            }
            let dock = h.app.workbench.dock();
            assert_eq!(dock.iter_all_tabs().count(), DockKind::of(stage).default_tabs().len(), "{stage:?} at {size:?}");
            for (_, leaf) in dock.iter_leaves() {
                assert!(leaf.rect.width() >= 100.0 && leaf.rect.height() >= 60.0, "{stage:?} at {size:?}: {leaf:?}");
                assert!(leaf.rect.right() <= size.x + 0.5, "{stage:?} at {size:?}: inside the window");
            }
        }
    }
}
