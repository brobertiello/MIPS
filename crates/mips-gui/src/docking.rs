//! Dock helpers for the tests: focusing, closing and re-opening tabs. They
//! take the [`Workbench`] and delegate to its per-stage docks (SS §5.1).

use crate::panels::Tab;
use crate::workbench::Workbench;
use crate::workbench::layout::group_tabs;

/// Whether `tab` is open in its home stage's dock.
pub fn is_open(wb: &Workbench, tab: Tab) -> bool {
    wb.is_open(tab)
}

/// Whether `tab` is drawn: its stage is shown and it is the front tab of its leaf.
pub fn is_active(wb: &Workbench, tab: Tab) -> bool {
    wb.is_active(tab)
}

/// Bring `tab` to the front (its alias in the current stage when there is
/// one), re-opening it first if it was hidden.
pub fn focus(wb: &mut Workbench, tab: Tab) {
    wb.focus(tab);
}

/// Hide `tab` if it is open (it stays hidden until it is focused again).
pub fn close(wb: &mut Workbench, tab: Tab) {
    if wb.is_open(tab) {
        wb.toggle_tab(tab);
    }
}

/// Hide an open tab, or show a hidden one in its home group.
pub fn toggle(wb: &mut Workbench, tab: Tab) {
    wb.toggle_tab(tab);
}

/// The tabs of `tab`'s home group in the default layout (optional tabs join
/// the group they belong to).
pub fn default_group(tab: Tab) -> Vec<Tab> {
    let mut tabs = group_tabs(tab.group()).to_vec();
    if !tabs.contains(&tab) {
        tabs.push(tab);
    }
    tabs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::Stage;

    fn leaf_of(wb: &Workbench, tab: Tab) -> Vec<Tab> {
        let dock = &wb.kind_layout(wb.kind_of(tab.stage())).dock;
        let path = dock.find_tab(&tab).expect("tab open");
        dock.leaf(path.node_path()).unwrap().tabs.clone()
    }

    #[test]
    fn default_layouts_hold_every_tab_once() {
        let mut wb = Workbench::new();
        for tab in Tab::ALL {
            assert_eq!(is_open(&wb, tab), !tab.is_optional(), "{tab:?}");
        }
        for stage in Stage::ALL {
            let dock = &wb.kind_layout(wb.kind_of(stage)).dock;
            assert!(dock.iter_all_tabs().all(|(_, t)| t.stage() == stage), "{stage:?} holds only its own tabs");
        }
        for tab in [Tab::Bitmap, Tab::Keyboard] {
            focus(&mut wb, tab);
            assert!(is_active(&wb, tab), "{tab:?} opens");
            assert!(leaf_of(&wb, tab).contains(&Tab::Machine), "{tab:?} joins the top dock");
        }
    }

    #[test]
    fn groups_match_design() {
        assert_eq!(default_group(Tab::Editor), vec![Tab::Editor]);
        assert_eq!(default_group(Tab::Messages), vec![Tab::Console, Tab::Messages]);
        assert_eq!(
            default_group(Tab::Registers),
            vec![Tab::Registers, Tab::Fpu, Tab::Cp0, Tab::Memory, Tab::Stack, Tab::Variables]
        );
        assert_eq!(default_group(Tab::Symbols), vec![Tab::Report, Tab::Symbols, Tab::MemoryLayout, Tab::Encoding]);
        assert_eq!(
            default_group(Tab::Keyboard),
            vec![Tab::Machine, Tab::Pipeline, Tab::Devices, Tab::Inspector, Tab::Keyboard]
        );
        assert_eq!(default_group(Tab::Problems), vec![Tab::Reference, Tab::Outline, Tab::Problems, Tab::Examples]);
    }

    #[test]
    fn closed_tab_reopens_beside_its_group() {
        let mut wb = Workbench::new();
        close(&mut wb, Tab::Messages);
        assert!(!is_open(&wb, Tab::Messages));
        focus(&mut wb, Tab::Messages);
        assert_eq!(leaf_of(&wb, Tab::Messages), vec![Tab::Console, Tab::Messages]);
        // It is the active tab of that group.
        assert!(is_active(&wb, Tab::Messages));
    }

    #[test]
    fn focus_selects_open_tab() {
        let mut wb = Workbench::new();
        focus(&mut wb, Tab::TextSegment);
        assert_eq!(wb.stage, Stage::Assemble);
        let path = wb.dock().find_tab(&Tab::TextSegment).unwrap();
        let leaf = wb.dock().leaf(path.node_path()).unwrap();
        assert_eq!(leaf.tabs[leaf.active.0], Tab::TextSegment);
        assert_eq!(wb.dock().focused_leaf(), Some(path.node_path()));
    }

    #[test]
    fn active_tabs() {
        let mut wb = Workbench::new();
        // The first tab of every group is in front by default, in the stage shown.
        assert!(is_active(&wb, Tab::Editor) && is_active(&wb, Tab::Reference));
        assert!(!is_active(&wb, Tab::Outline) && !is_active(&wb, Tab::Registers), "behind / not shown");
        focus(&mut wb, Tab::Outline);
        assert!(is_active(&wb, Tab::Outline) && !is_active(&wb, Tab::Reference) && is_active(&wb, Tab::Editor));
        focus(&mut wb, Tab::Registers);
        assert!(is_active(&wb, Tab::Registers) && !is_active(&wb, Tab::Editor));
        close(&mut wb, Tab::Registers);
        assert!(!is_active(&wb, Tab::Registers) && is_active(&wb, Tab::Fpu));
    }

    #[test]
    fn toggle_and_lonely_tabs() {
        let mut wb = Workbench::new();
        toggle(&mut wb, Tab::Reference);
        assert!(!is_open(&wb, Tab::Reference));
        toggle(&mut wb, Tab::Reference);
        assert!(is_open(&wb, Tab::Reference));
        assert_eq!(leaf_of(&wb, Tab::Reference)[0], Tab::Reference, "back in its place");
        // Hiding a whole group and showing one tab again builds its leaf beside the main view.
        for tab in group_tabs(crate::workbench::DockGroup::WriteSide) {
            close(&mut wb, *tab);
        }
        assert_eq!(wb.write.dock.iter_all_tabs().count(), 1, "only the editor is left");
        focus(&mut wb, Tab::Examples);
        assert_eq!(leaf_of(&wb, Tab::Examples), vec![Tab::Examples]);
        assert_eq!(leaf_of(&wb, Tab::Editor), vec![Tab::Editor]);
        focus(&mut wb, Tab::Outline);
        assert_eq!(leaf_of(&wb, Tab::Outline), vec![Tab::Outline, Tab::Examples]);
        // The main view is never closed.
        close(&mut wb, Tab::Editor);
        assert!(is_open(&wb, Tab::Editor));
    }
}
