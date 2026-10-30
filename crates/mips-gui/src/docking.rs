//! Dock layout helpers: focusing, closing and re-opening tabs.

use crate::panels::Tab;
use crate::workbench::layout::default_layout;
use egui_dock::DockState;

/// Whether `tab` is currently open somewhere in the dock.
pub fn is_open(dock: &DockState<Tab>, tab: Tab) -> bool {
    dock.find_tab(&tab).is_some()
}

/// Whether `tab` is open and the front (active) tab of its tab group, i.e. it
/// is being drawn.
pub fn is_active(dock: &DockState<Tab>, tab: Tab) -> bool {
    dock.find_tab(&tab).is_some_and(|path| dock.leaf(path.node_path()).is_ok_and(|leaf| leaf.active == path.tab))
}

/// Bring `tab` to the front of its tab group and focus that group,
/// re-opening it first if it was closed.
pub fn focus(dock: &mut DockState<Tab>, tab: Tab) {
    if !is_open(dock, tab) {
        reopen(dock, tab);
    }
    if let Some(path) = dock.find_tab(&tab) {
        let _ = dock.set_active_tab(path);
        dock.set_focused_node_and_surface(path.node_path());
    }
}

/// Close `tab` if it is open.
pub fn close(dock: &mut DockState<Tab>, tab: Tab) {
    if let Some(path) = dock.find_tab(&tab) {
        dock.remove_tab(path);
    }
}

/// Close an open tab, or open (and focus) a closed one.
pub fn toggle(dock: &mut DockState<Tab>, tab: Tab) {
    if is_open(dock, tab) { close(dock, tab) } else { focus(dock, tab) }
}

/// The tab of the default layout whose group a tab joins. The thirteen tabs
/// added for the workbench are not in today's layout: each joins the group of
/// its nearest original tab, so Go to panel can open it.
fn anchor(tab: Tab) -> Tab {
    match tab {
        Tab::Outline | Tab::Problems | Tab::Examples => Tab::Reference,
        Tab::Report | Tab::MemoryLayout | Tab::Stack | Tab::Variables => Tab::Symbols,
        Tab::Encoding | Tab::Machine | Tab::Devices => Tab::Inspector,
        Tab::Code => Tab::TextSegment,
        Tab::Fpu | Tab::Cp0 => Tab::Registers,
        other => other,
    }
}

/// The tabs that share a group with `tab` in the default layout (for a tab
/// that is not in it, the group of its nearest original tab).
pub fn default_group(tab: Tab) -> Vec<Tab> {
    let anchor = anchor(tab);
    let layout = default_layout();
    layout
        .iter_leaves()
        .map(|(_, leaf)| leaf.tabs().to_vec())
        .find(|tabs| tabs.contains(&anchor))
        .unwrap_or_else(|| vec![tab])
}

/// Put a closed tab back where it belongs: next to a tab of its default
/// group if one is open, otherwise in the focused (or first) group.
fn reopen(dock: &mut DockState<Tab>, tab: Tab) {
    for sibling in default_group(tab) {
        if sibling == tab {
            continue;
        }
        if let Some(path) = dock.find_tab(&sibling)
            && let Ok(leaf) = dock.leaf_mut(path.node_path())
        {
            leaf.append_tab(tab);
            return;
        }
    }
    dock.push_to_focused_leaf(tab);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf_of(dock: &DockState<Tab>, tab: Tab) -> Vec<Tab> {
        let path = dock.find_tab(&tab).expect("tab open");
        dock.leaf(path.node_path()).unwrap().tabs().to_vec()
    }

    #[test]
    fn default_layout_has_every_tab_once() {
        // The transitional layout holds the twelve original tabs; the
        // workbench's new tabs open beside their nearest group.
        let dock = default_layout();
        let original = &Tab::ALL[..12];
        for &tab in original {
            assert!(is_open(&dock, tab), "{tab:?} missing from default layout");
        }
        assert_eq!(dock.iter_all_tabs().count(), original.len());
        let mut dock = default_layout();
        for &tab in &Tab::ALL[12..] {
            focus(&mut dock, tab);
            assert!(is_active(&dock, tab), "{tab:?} opens");
        }
        assert!(leaf_of(&dock, Tab::Fpu).contains(&Tab::Registers));
        assert!(leaf_of(&dock, Tab::Code).contains(&Tab::TextSegment));
        assert_eq!(dock.iter_all_tabs().count(), Tab::ALL.len());
    }

    #[test]
    fn groups_match_design() {
        assert_eq!(default_group(Tab::Editor), vec![Tab::Editor, Tab::TextSegment]);
        assert_eq!(default_group(Tab::Messages), vec![Tab::Console, Tab::Messages, Tab::Pipeline]);
        assert_eq!(default_group(Tab::Registers), vec![Tab::Registers]);
        assert_eq!(default_group(Tab::Symbols), vec![Tab::Memory, Tab::Symbols]);
        assert_eq!(default_group(Tab::Keyboard), vec![Tab::Inspector, Tab::Reference, Tab::Bitmap, Tab::Keyboard]);
    }

    #[test]
    fn closed_tab_reopens_beside_its_group() {
        let mut dock = default_layout();
        close(&mut dock, Tab::Messages);
        assert!(!is_open(&dock, Tab::Messages));
        focus(&mut dock, Tab::Messages);
        assert!(leaf_of(&dock, Tab::Messages).contains(&Tab::Console));
        // It is the active tab of that group.
        let path = dock.find_tab(&Tab::Messages).unwrap();
        let leaf = dock.leaf(path.node_path()).unwrap();
        assert_eq!(leaf.tabs()[leaf.active.0], Tab::Messages);
    }

    #[test]
    fn focus_selects_open_tab() {
        let mut dock = default_layout();
        focus(&mut dock, Tab::TextSegment);
        let path = dock.find_tab(&Tab::TextSegment).unwrap();
        let leaf = dock.leaf(path.node_path()).unwrap();
        assert_eq!(leaf.tabs()[leaf.active.0], Tab::TextSegment);
        assert_eq!(dock.focused_leaf(), Some(path.node_path()));
    }

    #[test]
    fn active_tabs() {
        let mut dock = default_layout();
        // The first tab of every group is in front by default.
        assert!(is_active(&dock, Tab::Editor) && is_active(&dock, Tab::Registers));
        assert!(!is_active(&dock, Tab::TextSegment));
        focus(&mut dock, Tab::TextSegment);
        assert!(is_active(&dock, Tab::TextSegment) && !is_active(&dock, Tab::Editor));
        close(&mut dock, Tab::Editor);
        assert!(!is_active(&dock, Tab::Editor));
    }

    #[test]
    fn toggle_and_lonely_tabs() {
        let mut dock = default_layout();
        toggle(&mut dock, Tab::Registers);
        assert!(!is_open(&dock, Tab::Registers));
        // Registers has no siblings: it goes to the focused/first group.
        toggle(&mut dock, Tab::Registers);
        assert!(is_open(&dock, Tab::Registers));
        // Closing everything and re-opening still works.
        for tab in Tab::ALL {
            close(&mut dock, tab);
        }
        assert_eq!(dock.iter_all_tabs().count(), 0);
        focus(&mut dock, Tab::Editor);
        focus(&mut dock, Tab::TextSegment);
        assert_eq!(leaf_of(&dock, Tab::Editor), vec![Tab::Editor, Tab::TextSegment]);
    }
}
