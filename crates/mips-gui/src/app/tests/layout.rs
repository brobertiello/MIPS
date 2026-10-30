//! Dock layout tests.

use super::*;

#[test]
fn view_commands_change_the_dock() {
    let mut h = Harness::new();
    h.app.shell.commands.push(Command::ToggleTab(Tab::Pipeline));
    h.frame();
    assert!(!h.app.workbench.is_open(Tab::Pipeline));
    h.app.shell.commands.push(Command::Act(Action::Focus(Tab::Pipeline)));
    h.frame();
    assert!(h.app.workbench.is_open(Tab::Pipeline));
    h.app.shell.commands.push(Command::ToggleTab(Tab::Memory));
    h.app.shell.commands.push(Command::ResetLayout);
    h.frame();
    assert!(h.app.workbench.is_open(Tab::Memory));
    h.app.actions.push(Action::ShowInMemory(0x1001_0000));
    h.app.actions.push(Action::ShowReference(RefTarget::Topic("getting-started".into())));
    h.app.actions.push(Action::GotoSource(SourceLoc::new(0, 3)));
    h.frame();
    assert!(h.app.shell.commands.is_empty() && h.app.actions.is_empty());
    let path = h.app.workbench.dock().find_tab(&Tab::Reference).unwrap();
    let leaf = h.app.workbench.dock().leaf(path.node_path()).unwrap();
    assert_eq!(leaf.tabs()[leaf.active.0], Tab::Reference);
}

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
