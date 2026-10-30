//! Keyboard navigation of the app menu and the Export menu (SS §7.4).
//!
//! egui menus have no keyboard navigation of their own, so the menus keep the
//! hot row as egui's keyboard focus: a focused `wb::menu` row is painted hot,
//! and Enter (egui's keyboard click) activates it. Each frame records which
//! rows can be reached ([`NavMap`]: the columns, top to bottom, and the rows of
//! each open submenu); the next frame moves the focus with the arrow keys:
//! Up/Down within a column (wrapping), Left/Right between columns, Right into a
//! submenu (opening it) and Left back out of one. Esc closes the menu (the
//! popup does that itself).

use eframe::egui::containers::menu::{MenuState, SubMenu, find_menu_root};
use eframe::egui::{Context, FocusDirection, Id, Key, Modifiers, Response, Ui};

/// The rows of an open submenu.
#[derive(Clone, Debug, PartialEq)]
pub struct SubList {
    /// The row that opened it.
    pub parent: Id,
    /// The submenu's menu id (its `MenuState`).
    pub menu: Id,
    pub rows: Vec<Id>,
}

/// The rows the keyboard can reach, as the last frame drew them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavMap {
    /// The root menu's id (its `MenuState`).
    pub root: Option<Id>,
    /// Each column's rows, top to bottom.
    pub cols: Vec<Vec<Id>>,
    /// The rows of each submenu that was open.
    pub subs: Vec<SubList>,
    /// Rows that open a submenu.
    pub parents: Vec<Id>,
}

/// An arrow key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl Arrow {
    pub const ALL: [Arrow; 4] = [Arrow::Up, Arrow::Down, Arrow::Left, Arrow::Right];

    fn key(self) -> Key {
        match self {
            Arrow::Up => Key::ArrowUp,
            Arrow::Down => Key::ArrowDown,
            Arrow::Left => Key::ArrowLeft,
            Arrow::Right => Key::ArrowRight,
        }
    }
}

/// What an arrow key does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Move {
    /// The row to focus.
    pub focus: Option<Id>,
    /// Open this row's submenu and focus its first row once it shows.
    pub open: Option<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Col(usize, usize),
    Sub(usize, usize),
}

fn wrap(i: usize, delta: isize, len: usize) -> usize {
    (i as isize + delta).rem_euclid(len as isize) as usize
}

impl NavMap {
    /// The keyboard can reach this row.
    pub fn contains(&self, id: Id) -> bool {
        self.locate(id).is_some()
    }

    fn locate(&self, id: Id) -> Option<Place> {
        for (c, col) in self.cols.iter().enumerate() {
            if let Some(r) = col.iter().position(|&x| x == id) {
                return Some(Place::Col(c, r));
            }
        }
        for (s, sub) in self.subs.iter().enumerate() {
            if let Some(r) = sub.rows.iter().position(|&x| x == id) {
                return Some(Place::Sub(s, r));
            }
        }
        None
    }

    /// The menu (`MenuState` id) whose rows include `id`.
    pub fn menu_of(&self, id: Id) -> Option<Id> {
        match self.locate(id)? {
            Place::Col(..) => self.root,
            Place::Sub(s, _) => Some(self.subs[s].menu),
        }
    }

    /// The first row of `parent`'s submenu, when it was open.
    fn first_child(&self, parent: Id) -> Option<Id> {
        self.subs.iter().find(|s| s.parent == parent).and_then(|s| s.rows.first().copied())
    }

    /// Right on a submenu row: into its open submenu, or open it.
    fn enter(&self, row: Id) -> Option<Move> {
        if !self.parents.contains(&row) {
            return None;
        }
        Some(match self.first_child(row) {
            Some(first) => Move { focus: Some(first), open: None },
            None => Move { focus: None, open: Some(row) },
        })
    }

    /// Where `arrow` takes the focus from `focused`.
    pub fn step(&self, focused: Option<Id>, arrow: Arrow) -> Move {
        let to = |id: Id| Move { focus: Some(id), open: None };
        let Some(place) = focused.and_then(|f| self.locate(f)) else {
            // Nothing hot yet: the first row of the first column.
            return self.cols.iter().find_map(|c| c.first().copied()).map_or(Move::default(), to);
        };
        match (place, arrow) {
            (Place::Col(c, r), Arrow::Up | Arrow::Down) => {
                let col = &self.cols[c];
                to(col[wrap(r, if arrow == Arrow::Up { -1 } else { 1 }, col.len())])
            }
            (Place::Col(c, r), Arrow::Left | Arrow::Right) => {
                if arrow == Arrow::Right
                    && let Some(m) = self.enter(self.cols[c][r])
                {
                    return m;
                }
                let n = self.cols.len();
                let delta = if arrow == Arrow::Left { -1 } else { 1 };
                // The next column that has rows (they all do; an empty one is skipped).
                let mut next = wrap(c, delta, n);
                while self.cols[next].is_empty() && next != c {
                    next = wrap(next, delta, n);
                }
                let col = &self.cols[next];
                to(col[r.min(col.len() - 1)])
            }
            (Place::Sub(s, r), Arrow::Up | Arrow::Down) => {
                let rows = &self.subs[s].rows;
                to(rows[wrap(r, if arrow == Arrow::Up { -1 } else { 1 }, rows.len())])
            }
            (Place::Sub(s, _), Arrow::Left) => to(self.subs[s].parent),
            (Place::Sub(s, r), Arrow::Right) => self.enter(self.subs[s].rows[r]).unwrap_or_default(),
        }
    }
}

/// The map and pending submenu entry the last frame stored under `state`.
pub fn load(ctx: &Context, state: Id) -> (NavMap, Option<Id>) {
    ctx.data(|d| d.get_temp::<(NavMap, Option<Id>)>(state)).unwrap_or_default()
}

/// One frame of a menu's keyboard navigation: [`Nav::begin`] applies the arrow
/// keys to the last frame's map, the rows register themselves while they are
/// drawn, and [`Nav::end`] stores the new map.
pub struct Nav {
    state: Id,
    next: NavMap,
    /// The rows of the submenus being drawn (innermost last).
    stack: Vec<Vec<Id>>,
    /// A submenu opened with Right: focus its first row once it is drawn.
    pending: Option<Id>,
    /// The focus is on one of the menu's rows (moving the pointer over a row then moves it there).
    keyboard: bool,
}

impl Nav {
    /// Start a frame of the menu whose content `ui` is (inside the popup).
    pub fn begin(ui: &mut Ui, state: Id) -> Self {
        let ctx = ui.ctx().clone();
        let (last, mut pending) = load(&ctx, state);
        let root = find_menu_root(ui).id;
        let arrows: Vec<Arrow> =
            Arrow::ALL.into_iter().filter(|a| ui.input_mut(|i| i.consume_key(Modifiers::NONE, a.key()))).collect();
        let mut keyboard = ctx.memory(|m| m.focused()).is_some_and(|f| last.contains(f));
        let last = NavMap { root: Some(root), ..last };
        for arrow in &arrows {
            let mv = last.step(ctx.memory(|m| m.focused()), *arrow);
            if let Some(focus) = mv.focus {
                ctx.memory_mut(|m| m.request_focus(focus));
                // Moving to another row closes a submenu opened from the row left behind.
                if let Some(menu) = last.menu_of(focus) {
                    let own = SubMenu::id_from_widget_id(focus);
                    MenuState::from_id(&ctx, menu, |s| {
                        if s.open_item != Some(own) {
                            s.open_item = None;
                        }
                    });
                }
                keyboard = true;
            }
            if let Some(row) = mv.open
                && let Some(menu) = last.menu_of(row)
            {
                let sub = SubMenu::id_from_widget_id(row);
                MenuState::mark_shown(&ctx, sub);
                MenuState::from_id(&ctx, menu, |s| s.open_item = Some(sub));
                pending = Some(row);
                keyboard = true;
            }
        }
        if !arrows.is_empty() {
            // The arrows were ours: egui must not also move the focus to the nearest widget.
            ctx.memory_mut(|m| m.move_focus(FocusDirection::None));
        }
        Self { state, next: NavMap { root: Some(root), ..NavMap::default() }, stack: Vec::new(), pending, keyboard }
    }

    /// The rows that follow belong to a new column.
    pub fn column(&mut self) {
        self.next.cols.push(Vec::new());
    }

    /// A row the keyboard can reach was drawn (`parent`: it opens a submenu).
    pub fn push(&mut self, ui: &Ui, row: &Response, parent: bool) {
        match self.stack.last_mut() {
            Some(sub) => sub.push(row.id),
            None => match self.next.cols.last_mut() {
                Some(col) => col.push(row.id),
                None => self.next.cols.push(vec![row.id]),
            },
        }
        if parent {
            self.next.parents.push(row.id);
        }
        // While the keyboard drives the menu, the pointer moving over a row makes it the hot one.
        if self.keyboard && row.hovered() && !row.has_focus() && ui.input(|i| i.pointer.is_moving()) {
            row.request_focus();
        }
    }

    /// Draw the content of `parent`'s submenu (`ui` is the submenu's content).
    pub fn submenu(&mut self, ui: &mut Ui, parent: Id, add: impl FnOnce(&mut Ui, &mut Nav)) {
        self.stack.push(Vec::new());
        add(ui, self);
        let rows = self.stack.pop().unwrap_or_default();
        if self.pending == Some(parent)
            && let Some(&first) = rows.first()
        {
            ui.memory_mut(|m| m.request_focus(first));
            self.pending = None;
        }
        self.next.subs.push(SubList { parent, menu: find_menu_root(ui).id, rows });
    }

    /// Store this frame's map for the next frame.
    pub fn end(self, ui: &Ui) {
        let Self { state, next, pending, .. } = self;
        ui.ctx().data_mut(|d| d.insert_temp(state, (next, pending)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(base: &str, n: usize) -> Vec<Id> {
        (0..n).map(|i| Id::new((base, i))).collect()
    }

    fn map() -> NavMap {
        NavMap { root: Some(Id::new("root")), cols: vec![ids("a", 3), ids("b", 2), ids("c", 4)], ..NavMap::default() }
    }

    fn focus(m: Move) -> Option<Id> {
        m.focus
    }

    #[test]
    fn arrows_move_within_and_between_columns() {
        let m = map();
        let (a, b, c) = (ids("a", 3), ids("b", 2), ids("c", 4));
        // Nothing hot: any arrow starts at the first row of the first column.
        for arrow in Arrow::ALL {
            assert_eq!(focus(m.step(None, arrow)), Some(a[0]));
            assert_eq!(focus(m.step(Some(Id::new("elsewhere")), arrow)), Some(a[0]));
        }
        assert_eq!(focus(m.step(Some(a[0]), Arrow::Down)), Some(a[1]));
        assert_eq!(focus(m.step(Some(a[2]), Arrow::Down)), Some(a[0]), "wraps");
        assert_eq!(focus(m.step(Some(a[0]), Arrow::Up)), Some(a[2]), "wraps");
        assert_eq!(focus(m.step(Some(a[1]), Arrow::Right)), Some(b[1]));
        assert_eq!(focus(m.step(Some(a[2]), Arrow::Right)), Some(b[1]), "the row index is kept within the column");
        assert_eq!(focus(m.step(Some(c[3]), Arrow::Right)), Some(a[2]), "wraps to the first column");
        assert_eq!(focus(m.step(Some(a[0]), Arrow::Left)), Some(c[0]));
        assert_eq!(m.menu_of(b[0]), Some(Id::new("root")));
        assert_eq!(m.menu_of(Id::new("elsewhere")), None);
    }

    #[test]
    fn right_enters_a_submenu_and_left_leaves_it() {
        let mut m = map();
        let a = ids("a", 3);
        let b = ids("b", 2);
        m.parents.push(a[1]);
        // Closed: Right opens it (the focus stays until its rows are drawn).
        assert_eq!(m.step(Some(a[1]), Arrow::Right), Move { focus: None, open: Some(a[1]) });
        // Open: Right goes to its first row; Up/Down stay inside; Left goes back.
        let sub = ids("s", 2);
        m.subs.push(SubList { parent: a[1], menu: Id::new("sub"), rows: sub.clone() });
        assert_eq!(focus(m.step(Some(a[1]), Arrow::Right)), Some(sub[0]));
        assert_eq!(focus(m.step(Some(sub[0]), Arrow::Down)), Some(sub[1]));
        assert_eq!(focus(m.step(Some(sub[1]), Arrow::Down)), Some(sub[0]));
        assert_eq!(focus(m.step(Some(sub[1]), Arrow::Left)), Some(a[1]));
        assert_eq!(m.step(Some(sub[1]), Arrow::Right), Move::default(), "not a submenu row");
        assert_eq!(m.menu_of(sub[0]), Some(Id::new("sub")));
        // A row without a submenu: Right moves to the next column.
        assert_eq!(focus(m.step(Some(a[0]), Arrow::Right)), Some(b[0]));
    }
}
