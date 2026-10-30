//! Dock layout tests.

use super::*;

#[test]
fn view_commands_change_the_dock() {
    let mut h = Harness::new();
    h.app.shell.commands.push(Command::ToggleTab(Tab::Pipeline));
    h.frame();
    assert!(!docking::is_open(&h.app.dock, Tab::Pipeline));
    h.app.shell.commands.push(Command::Act(Action::Focus(Tab::Pipeline)));
    h.frame();
    assert!(docking::is_open(&h.app.dock, Tab::Pipeline));
    h.app.shell.commands.push(Command::ToggleTab(Tab::Memory));
    h.app.shell.commands.push(Command::ResetLayout);
    h.frame();
    assert!(docking::is_open(&h.app.dock, Tab::Memory));
    h.app.actions.push(Action::ShowInMemory(0x1001_0000));
    h.app.actions.push(Action::ShowReference(RefTarget::Topic("getting-started".into())));
    h.app.actions.push(Action::GotoSource(SourceLoc::new(0, 3)));
    h.frame();
    assert!(h.app.shell.commands.is_empty() && h.app.actions.is_empty());
    let path = h.app.dock.find_tab(&Tab::Reference).unwrap();
    let leaf = h.app.dock.leaf(path.node_path()).unwrap();
    assert_eq!(leaf.tabs()[leaf.active.0], Tab::Reference);
}

#[test]
fn panels_manage_their_own_scrolling() {
    let mut h = Harness::new();
    let app = &mut h.app;
    let viewer = Viewer {
        panels: &mut app.panels,
        cx: PanelCtx {
            machine: &mut app.machine,
            doc: &mut app.doc,
            settings: &mut app.settings,
            log: &mut app.log,
            run: &app.run,
            nav: &mut app.nav,
            actions: &mut app.actions,
        },
    };
    for tab in Tab::ALL {
        assert_eq!(viewer.scroll_bars(&tab), [false, false], "{tab:?}");
    }
}
