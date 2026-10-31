//! Default dock trees, their px targets, where a tab goes home, and the
//! normalisation rules every dock is kept to (SS §5.3, §5.5, §5.6, §11.1).
//!
//! egui_dock stores split fractions, so the default trees are built from the
//! px targets for a body size: `fraction = 1 − (R + gap/2) / size` for a
//! right/bottom child of `R` px, and `(L + gap/2) / size` for a left/top one
//! (egui_dock centres the separator on `min + size · fraction`).

use super::{DockGroup, LayoutMode, Stage, StageLayout};
use crate::panels::Tab;
use eframe::egui::{Rect, Vec2, vec2};
use egui_dock::{DockState, Node, NodeIndex, SurfaceIndex, TabIndex, Tree};

/// The Write side dock in the default layout.
pub const WRITE_SIDE: [Tab; 4] = [Tab::Reference, Tab::Outline, Tab::Problems, Tab::Examples];
/// The Assemble side dock in the default layout.
pub const ASSEMBLE_SIDE: [Tab; 4] = [Tab::Report, Tab::Symbols, Tab::MemoryLayout, Tab::Encoding];
/// The Run top dock in the default layout (Bitmap and Keyboard are optional, not in it).
pub const RUN_TOP: [Tab; 4] = [Tab::Machine, Tab::Pipeline, Tab::Devices, Tab::Inspector];
/// The Run bottom dock in the default layout.
pub const RUN_BOTTOM: [Tab; 6] = [Tab::Registers, Tab::Fpu, Tab::Cp0, Tab::Memory, Tab::Stack, Tab::Variables];
/// The Run console dock in the default layout.
pub const RUN_CONSOLE: [Tab; 2] = [Tab::Console, Tab::Messages];
/// The merged right dock of the Compact Run layout (Console and Messages live in the drawer).
pub const RUN_MERGED: [Tab; 10] = [
    Tab::Registers,
    Tab::Machine,
    Tab::Memory,
    Tab::Stack,
    Tab::Pipeline,
    Tab::Devices,
    Tab::Inspector,
    Tab::Fpu,
    Tab::Cp0,
    Tab::Variables,
];

/// The main view of a stage: Editor, Listing or Code.
pub fn primary(stage: Stage) -> Tab {
    match stage {
        Stage::Write => Tab::Editor,
        Stage::Assemble => Tab::TextSegment,
        Stage::Run => Tab::Code,
    }
}

/// The tabs of a group's leaf in the default layout, in order.
pub fn group_tabs(group: DockGroup) -> &'static [Tab] {
    match group {
        DockGroup::WriteMain => &[Tab::Editor],
        DockGroup::WriteSide => &WRITE_SIDE,
        DockGroup::AssembleMain => &[Tab::TextSegment],
        DockGroup::AssembleSide => &ASSEMBLE_SIDE,
        DockGroup::RunMain => &[Tab::Code],
        DockGroup::RunConsole => &RUN_CONSOLE,
        DockGroup::RunTop => &RUN_TOP,
        DockGroup::RunBottom => &RUN_BOTTOM,
    }
}

/// The stage whose dock holds a group.
pub fn group_stage(group: DockGroup) -> Stage {
    group_tabs(group)[0].stage()
}

/// One dock: a stage's, or (`compact`) the merged Compact Run dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DockKind {
    pub stage: Stage,
    pub compact: bool,
}

impl DockKind {
    /// The Wide/Medium dock of a stage.
    pub fn of(stage: Stage) -> Self {
        Self { stage, compact: false }
    }

    /// The merged Compact Run dock.
    pub const RUN_COMPACT: DockKind = DockKind { stage: Stage::Run, compact: true };

    /// The stage's main view.
    pub fn primary(self) -> Tab {
        primary(self.stage)
    }

    /// Whether `tab` belongs in this dock: its home stage, and not a console
    /// tab in the Compact dock (they live in the drawer).
    pub fn holds(self, tab: Tab) -> bool {
        tab.stage() == self.stage && !(self.compact && tab.group() == DockGroup::RunConsole)
    }

    /// The leaf a tab lives in: its group's, or the merged leaf (keyed
    /// `RunTop`) for every Run side tab of the Compact dock.
    pub fn home(self, tab: Tab) -> DockGroup {
        match tab.group() {
            DockGroup::RunBottom if self.compact => DockGroup::RunTop,
            group => group,
        }
    }

    /// The non-optional tabs of this dock, in default order (primary first).
    pub fn default_tabs(self) -> Vec<Tab> {
        let mut tabs = vec![self.primary()];
        match (self.stage, self.compact) {
            (Stage::Write, _) => tabs.extend(WRITE_SIDE),
            (Stage::Assemble, _) => tabs.extend(ASSEMBLE_SIDE),
            (Stage::Run, false) => {
                tabs.extend(RUN_TOP);
                tabs.extend(RUN_BOTTOM);
                tabs.extend(RUN_CONSOLE);
            }
            (Stage::Run, true) => tabs.extend(RUN_MERGED),
        }
        tabs
    }

    /// A tab's place in its home leaf: the default order, optional tabs last.
    fn rank(self, tab: Tab) -> usize {
        let order: &[Tab] = match self.home(tab) {
            DockGroup::RunTop if self.compact => &RUN_MERGED,
            group => group_tabs(group),
        };
        order.iter().position(|&t| t == tab).unwrap_or(order.len() + tab as usize)
    }
}

/// Dock sizes in points at the default text size (SS §5.3, §11.1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PxTargets {
    pub write_side: f32,
    pub assemble_side: f32,
    /// The Run right column (Compact: the merged dock).
    pub run_side: f32,
    /// The Run top dock (Machine …).
    pub run_top: f32,
    pub console: f32,
}

impl PxTargets {
    pub fn of(mode: LayoutMode) -> Self {
        match mode {
            LayoutMode::Wide => {
                Self { write_side: 480.0, assemble_side: 500.0, run_side: 560.0, run_top: 330.0, console: 196.0 }
            }
            LayoutMode::Medium => {
                Self { write_side: 480.0, assemble_side: 480.0, run_side: 480.0, run_top: 256.0, console: 168.0 }
            }
            LayoutMode::Compact => {
                Self { write_side: 400.0, assemble_side: 400.0, run_side: 400.0, run_top: 256.0, console: 168.0 }
            }
        }
    }

    /// The side dock (right column) width of a stage.
    pub fn side(self, stage: Stage) -> f32 {
        match stage {
            Stage::Write => self.write_side,
            Stage::Assemble => self.assemble_side,
            Stage::Run => self.run_side,
        }
    }
}

/// The body the default trees are computed for: the reference window of a
/// mode (1440 × 900, 1280 × 800, 1024 × 768) minus the 56 px header, the
/// 34 px status bar, the Run stage's 30 px history bar and the gutters
/// (SS §4.1: 1400 × 778 for Write and Assemble, 1400 × 748 for Run).
pub fn reference_body(stage: Stage, mode: LayoutMode) -> Vec2 {
    let window = match mode {
        LayoutMode::Wide => vec2(1440.0, 900.0),
        LayoutMode::Medium => vec2(1280.0, 800.0),
        LayoutMode::Compact => vec2(1024.0, 768.0),
    };
    let history = if stage == Stage::Run { 30.0 } else { 0.0 };
    vec2(window.x - 2.0 * mode.gutter(), window.y - 56.0 - 34.0 - history - 2.0 * 16.0)
}

/// The smallest main view (Editor, Listing, Code) beside a side dock (px, SS §5.3).
pub const PRIMARY_MIN: f32 = 540.0;
/// The smallest side dock (px). When the window cannot hold both minimums
/// (only below about 964 px), the main view gives way and the side dock keeps
/// this (POLISH-KIT: Write and Assemble docks stay at least 380 wide).
pub const SIDE_MIN: f32 = 380.0;
/// The smallest Run top dock (Machine …), px.
pub const RUN_TOP_MIN: f32 = 180.0;
/// The smallest Run console dock, px.
pub const CONSOLE_MIN: f32 = 96.0;
/// The smallest Code view above the console, px.
pub const CODE_MIN: f32 = 200.0;
/// egui_dock keeps at least this much (px) on each side of a dragged gap
/// (`separator.extra` of the dock style).
pub const SEPARATOR_EXTRA: f32 = 160.0;

/// What a split of a dock separates, for px anchoring (SS §5.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitRole {
    /// The main column | the side column (right).
    Side,
    /// The Run top dock (Machine …) over the bottom dock (Registers …).
    RunTop,
    /// The Code view over the Run console dock.
    Console,
}

impl SplitRole {
    /// The anchored child's px target in `mode`, its minimum, the other
    /// child's minimum, and whether the anchored child is the second (right
    /// / bottom) one.
    fn sizes(self, stage: Stage, mode: LayoutMode) -> (f32, f32, f32, bool) {
        let px = PxTargets::of(mode);
        match self {
            SplitRole::Side => (px.side(stage), SIDE_MIN, PRIMARY_MIN, true),
            SplitRole::RunTop => (px.run_top, RUN_TOP_MIN, 0.0, false),
            SplitRole::Console => (px.console, CONSOLE_MIN, CODE_MIN, true),
        }
    }
}

/// What the split at `node` separates, when it is one of the designed gaps:
/// the main column from the side docks, the Run top dock from the bottom
/// dock, or the Code view from the console. Splits the user made by
/// dragging tabs have no role and keep their fractions.
pub fn split_role(tree: &Tree<Tab>, node: NodeIndex, kind: DockKind) -> Option<SplitRole> {
    let horizontal = match tree.iter().nth(node.0)? {
        Node::Horizontal(_) => true,
        Node::Vertical(_) => false,
        _ => return None,
    };
    let primary = kind.primary();
    let (first, second) = (subtree_tabs(tree, node.left()), subtree_tabs(tree, node.right()));
    if first.is_empty() || second.is_empty() || second.contains(&primary) {
        return None;
    }
    let console = |t: &Tab| t.group() == DockGroup::RunConsole;
    let home = |t: &Tab, g: DockGroup| kind.home(*t) == g;
    if horizontal {
        (first.contains(&primary) && !second.iter().any(console)).then_some(SplitRole::Side)
    } else if first.contains(&primary) {
        (!kind.compact && second.iter().all(console)).then_some(SplitRole::Console)
    } else {
        let top = first.iter().all(|t| home(t, DockGroup::RunTop));
        let bottom = second.iter().all(|t| home(t, DockGroup::RunBottom));
        (!kind.compact && top && bottom).then_some(SplitRole::RunTop)
    }
}

/// egui_dock's clamp of a dragged split (`separator.extra` on each side), so
/// a fraction written here is never changed by the dock itself.
fn clamp_like_dock(fraction: f32, size: f32) -> f32 {
    let m = (SEPARATOR_EXTRA / size).min(1.0);
    let (lo, hi) = (m.min(1.0 - m), (1.0 - m).max(m));
    fraction.clamp(lo, hi)
}

/// Px anchoring (SS §5.4): for every designed gap of the main surface, the
/// fraction that gives its dock the px target of `mode` (when `targets`, i.e.
/// the user has not sized the stage), or keeps the user's size; either way
/// within the minimums of SS §5.3 (when the body cannot hold both, the
/// anchored dock keeps its minimum and the other child gives way, down to the
/// dock's own drag limit). `body` is the rect the main surface is drawn in.
/// Returns every split of the main surface with its fraction now.
pub fn anchor(
    dock: &mut DockState<Tab>,
    kind: DockKind,
    body: Rect,
    mode: LayoutMode,
    targets: bool,
) -> Vec<(NodeIndex, f32)> {
    let gap = mode.gap();
    let tree = dock.main_surface_mut();
    let mut splits = Vec::new();
    let mut stack = vec![(NodeIndex::root(), body)];
    while let Some((node, rect)) = stack.pop() {
        let horizontal = match tree.iter().nth(node.0) {
            Some(Node::Horizontal(_)) => true,
            Some(Node::Vertical(_)) => false,
            _ => continue,
        };
        let role = split_role(tree, node, kind);
        let size = if horizontal { rect.width() } else { rect.height() };
        let Some(Node::Horizontal(split) | Node::Vertical(split)) = tree.iter_mut().nth(node.0) else {
            continue;
        };
        let mut fraction = split.fraction;
        if let Some(role) = role.filter(|_| size > 1.0) {
            let (target, min_fixed, min_other, second) = role.sizes(kind.stage, mode);
            let current = if second { size - (size * fraction + gap / 2.0) } else { size * fraction - gap / 2.0 };
            let want = if targets { target } else { current };
            let room = size - gap - min_other;
            let floor = min_fixed.min((size - gap - SEPARATOR_EXTRA).max(0.0));
            let px = want.min(room).max(floor);
            fraction = if second { fraction_second(px, size, gap) } else { fraction_first(px, size, gap) };
            fraction = clamp_like_dock(fraction, size);
            if (fraction - split.fraction).abs() > 1e-6 {
                split.fraction = fraction;
            } else {
                fraction = split.fraction;
            }
        }
        splits.push((node, fraction));
        let mid = if horizontal { rect.left() } else { rect.top() } + size * fraction;
        let (a, b) = ((mid - gap / 2.0).round(), (mid + gap / 2.0).round());
        let (first, second) = if horizontal {
            (
                Rect::from_x_y_ranges(rect.left()..=a, rect.y_range()),
                Rect::from_x_y_ranges(b..=rect.right(), rect.y_range()),
            )
        } else {
            (
                Rect::from_x_y_ranges(rect.x_range(), rect.top()..=a),
                Rect::from_x_y_ranges(rect.x_range(), b..=rect.bottom()),
            )
        };
        stack.push((node.left(), first));
        stack.push((node.right(), second));
    }
    splits
}

/// A fingerprint of a dock's main-surface structure (each node's kind and
/// each leaf's tabs): when it changed, a fraction may belong to another split.
pub fn shape(dock: &DockState<Tab>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for node in dock.main_surface().iter() {
        match node {
            Node::Empty => 0u8.hash(&mut h),
            Node::Leaf(leaf) => {
                1u8.hash(&mut h);
                leaf.tabs.hash(&mut h);
            }
            Node::Vertical(_) => 2u8.hash(&mut h),
            Node::Horizontal(_) => 3u8.hash(&mut h),
        }
    }
    h.finish()
}

/// The fraction that gives the first (left / top) child `px` of `size`.
pub fn fraction_first(px: f32, size: f32, gap: f32) -> f32 {
    ((px + gap / 2.0) / size).clamp(0.05, 0.95)
}

/// The fraction that gives the second (right / bottom) child `px` of `size`.
pub fn fraction_second(px: f32, size: f32, gap: f32) -> f32 {
    (1.0 - (px + gap / 2.0) / size).clamp(0.05, 0.95)
}

/// The default dock of `kind`, with fractions computed from the px targets
/// of `mode` for a body of `body` points. The primary leaf hides its tab
/// bar; every side leaf shows its first tab.
pub fn default_dock(kind: DockKind, body: Vec2, mode: LayoutMode) -> DockState<Tab> {
    let gap = mode.gap();
    let px = PxTargets::of(mode);
    let mut dock = DockState::new(vec![kind.primary()]);
    let tree = dock.main_surface_mut();
    let root = NodeIndex::root();
    let side = fraction_second(px.side(kind.stage), body.x, gap);
    match (kind.stage, kind.compact) {
        (Stage::Write, _) => {
            tree.split_right(root, side, WRITE_SIDE.to_vec());
        }
        (Stage::Assemble, _) => {
            tree.split_right(root, side, ASSEMBLE_SIDE.to_vec());
        }
        (Stage::Run, false) => {
            let [left, right] = tree.split_right(root, side, RUN_TOP.to_vec());
            tree.split_below(right, fraction_first(px.run_top, body.y, gap), RUN_BOTTOM.to_vec());
            tree.split_below(left, fraction_second(px.console, body.y, gap), RUN_CONSOLE.to_vec());
        }
        (Stage::Run, true) => {
            tree.split_right(root, side, RUN_MERGED.to_vec());
        }
    }
    finish_bars(&mut dock, kind);
    if let Some(path) = dock.find_tab(&kind.primary()) {
        dock.set_focused_node_and_surface(path.node_path());
    }
    dock
}

/// The default layout of `kind` for the reference body of `mode`.
pub fn default_layout(kind: DockKind, mode: LayoutMode) -> StageLayout {
    StageLayout::new(default_dock(kind, reference_body(kind.stage, mode), mode))
}

/// The primary leaf hides its tab bar; every other leaf shows it.
fn finish_bars(dock: &mut DockState<Tab>, kind: DockKind) {
    let primary = kind.primary();
    for (path, leaf) in dock.iter_leaves_mut() {
        leaf.tab_bar_hidden = path.surface.is_main() && leaf.tabs.contains(&primary);
        if leaf.active.0 >= leaf.tabs.len() {
            leaf.active = TabIndex(leaf.tabs.len().saturating_sub(1));
        }
    }
}

/// One bit per tab.
pub(super) fn bit(tab: Tab) -> u32 {
    1 << (tab as u32)
}

/// Repair a dock against the rules of SS §5.5 (every frame for the active
/// stage, and after loading):
///
/// 1. the primary tab exists once, in the main surface, alone in a leaf whose
///    tab bar is hidden: other tabs dropped into that leaf go to their home;
/// 2. every other leaf shows its tab bar;
/// 3. (the primary never floats: `TabViewer::allowed_in_windows`);
/// 4. tabs of another stage (and console tabs in the Compact dock) are dropped;
/// 5. missing non-optional tabs whose group is not hidden and which are not in
///    `hidden_tabs` are re-added to their home leaf.
///
/// Returns false when the dock cannot be repaired (a duplicate tab, or no
/// primary in the main surface): the caller resets it to its default.
pub fn normalize(layout: &mut StageLayout, kind: DockKind, mode: LayoutMode) -> bool {
    let primary = kind.primary();
    let mut present = 0u32;
    for (_, &tab) in layout.dock.iter_all_tabs() {
        if present & bit(tab) != 0 {
            return false;
        }
        present |= bit(tab);
    }
    if layout.dock.main_surface().find_tab(&primary).is_none() {
        return false;
    }
    if Tab::ALL.iter().any(|&t| present & bit(t) != 0 && !kind.holds(t)) {
        layout.dock.retain_tabs(|t| kind.holds(*t));
    }
    // A tab in the dock is not hidden; each hidden tab and group is listed once.
    let mut seen = present;
    layout.hidden_tabs.retain(|&t| {
        let keep = kind.holds(t) && seen & bit(t) == 0 && !t.is_primary();
        seen |= bit(t);
        keep
    });
    let mut groups = Vec::new();
    layout.hidden_groups.retain(|&g| {
        let keep = group_stage(g) == kind.stage && !groups.contains(&g);
        groups.push(g);
        keep
    });

    // 1. Tabs dropped into the primary leaf go home.
    let Some((node, _)) = layout.dock.main_surface().find_tab(&primary) else {
        return false;
    };
    let strays: Vec<Tab> = match layout.dock.main_surface_mut().leaf_mut(node) {
        Ok(leaf) if leaf.tabs.len() > 1 => {
            let strays = leaf.tabs.iter().copied().filter(|&t| t != primary).collect();
            leaf.tabs.retain(|&t| t == primary);
            leaf.active = TabIndex(0);
            strays
        }
        _ => Vec::new(),
    };
    for tab in strays {
        place(&mut layout.dock, kind, tab, mode, true);
    }

    // 2. Tab bars (and active indices in range).
    finish_bars(&mut layout.dock, kind);

    // 5. Missing tabs come back home.
    for tab in kind.default_tabs() {
        if layout.dock.find_tab(&tab).is_none()
            && !layout.hidden_tabs.contains(&tab)
            && !layout.hidden_groups.contains(&tab.group())
        {
            place(&mut layout.dock, kind, tab, mode, false);
        }
    }
    true
}

/// Put `tab` in its home leaf of the main surface, in its default order:
/// beside the tabs of its group, or in a new leaf at the group's designed
/// position (SS §5.6). `activate` brings it to the front of that leaf.
/// Returns the leaf.
pub fn place(dock: &mut DockState<Tab>, kind: DockKind, tab: Tab, mode: LayoutMode, activate: bool) -> NodeIndex {
    let tree = dock.main_surface_mut();
    let node = match home_leaf(tree, kind, kind.home(tab)) {
        Some(node) => {
            let leaf = tree.leaf_mut(node).expect("a leaf");
            let rank = kind.rank(tab);
            let at = leaf
                .tabs
                .iter()
                .position(|&t| kind.home(t) == kind.home(tab) && kind.rank(t) > rank)
                .unwrap_or(leaf.tabs.len());
            leaf.tabs.insert(at, tab);
            if activate {
                leaf.active = TabIndex(at);
            } else if leaf.tabs.len() > 1 && at <= leaf.active.0 {
                leaf.active.0 += 1;
            }
            node
        }
        None => build_home(tree, kind, tab, mode),
    };
    if activate {
        dock.set_focused_node_and_surface(egui_dock::NodePath::new(SurfaceIndex::main(), node));
    }
    node
}

/// The main-surface leaf that holds the most tabs of `home` (never the primary's).
pub(super) fn home_leaf(tree: &Tree<Tab>, kind: DockKind, home: DockGroup) -> Option<NodeIndex> {
    let primary = kind.primary();
    let mut best: Option<(NodeIndex, usize)> = None;
    for (i, node) in tree.iter().enumerate() {
        let Some(leaf) = node.get_leaf() else { continue };
        if leaf.tabs.contains(&primary) {
            continue;
        }
        let count = leaf.tabs.iter().filter(|&&t| kind.home(t) == home).count();
        if count > 0 && best.is_none_or(|(_, c)| count > c) {
            best = Some((NodeIndex(i), count));
        }
    }
    best.map(|(node, _)| node)
}

/// Build a leaf for `tab` at its group's designed position (SS §5.6):
/// a side dock right of the main column; the console below the primary; the
/// Run top dock above the bottom dock and the bottom dock below the top dock,
/// or right of the main column when the other one is gone.
fn build_home(tree: &mut Tree<Tab>, kind: DockKind, tab: Tab, mode: LayoutMode) -> NodeIndex {
    let gap = mode.gap();
    let px = PxTargets::of(mode);
    let body = reference_body(kind.stage, mode);
    let size = |tree: &Tree<Tab>, node: NodeIndex| node_rect(tree, node).map_or(body, |r| r.size());
    let side = |tree: &mut Tree<Tab>| {
        let anchor = main_column(tree, kind);
        let w = size(tree, anchor).x;
        tree.split_right(anchor, fraction_second(px.side(kind.stage), w, gap), vec![tab])[1]
    };
    match kind.home(tab) {
        DockGroup::RunConsole => {
            let anchor = tree.find_tab(&kind.primary()).map_or(NodeIndex::root(), |(n, _)| n);
            let h = size(tree, anchor).y;
            tree.split_below(anchor, fraction_second(px.console, h, gap), vec![tab])[1]
        }
        DockGroup::RunTop if !kind.compact => match home_leaf(tree, kind, DockGroup::RunBottom) {
            Some(bottom) => {
                let h = size(tree, bottom).y;
                tree.split_above(bottom, fraction_first(px.run_top, h, gap), vec![tab])[1]
            }
            None => side(tree),
        },
        DockGroup::RunBottom => match home_leaf(tree, kind, DockGroup::RunTop) {
            Some(top) => {
                let h = size(tree, top).y;
                tree.split_below(top, fraction_first(px.run_top, h, gap), vec![tab])[1]
            }
            None => side(tree),
        },
        _ => side(tree),
    }
}

/// The largest subtree around the primary leaf that holds only the main
/// column (the primary, and the console in the Wide Run dock).
fn main_column(tree: &Tree<Tab>, kind: DockKind) -> NodeIndex {
    let primary = kind.primary();
    let in_column = |t: Tab| t == primary || (!kind.compact && t.group() == DockGroup::RunConsole);
    let Some((mut node, _)) = tree.find_tab(&primary) else {
        return NodeIndex::root();
    };
    while let Some(parent) = node.parent() {
        if subtree_tabs(tree, parent).into_iter().all(in_column) {
            node = parent;
        } else {
            break;
        }
    }
    node
}

/// Every tab in the subtree of `node`.
fn subtree_tabs(tree: &Tree<Tab>, node: NodeIndex) -> Vec<Tab> {
    let mut tabs = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match tree.iter().nth(n.0) {
            Some(Node::Leaf(leaf)) => tabs.extend(leaf.tabs.iter().copied()),
            Some(Node::Horizontal(_) | Node::Vertical(_)) => stack.extend([n.left(), n.right()]),
            _ => {}
        }
    }
    tabs
}

/// A node's rect from the last frame, when it has been laid out.
fn node_rect(tree: &Tree<Tab>, node: NodeIndex) -> Option<Rect> {
    tree.iter().nth(node.0).and_then(Node::rect).filter(|r| r.is_finite() && r.width() > 1.0 && r.height() > 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(dock: &DockState<Tab>) -> Vec<Vec<Tab>> {
        dock.iter_leaves().map(|(_, leaf)| leaf.tabs.clone()).collect()
    }

    fn leaf_of(dock: &DockState<Tab>, tab: Tab) -> Vec<Tab> {
        let path = dock.find_tab(&tab).expect("tab open");
        dock.leaf(path.node_path()).unwrap().tabs.clone()
    }

    #[test]
    fn default_trees_match_the_design() {
        let body = reference_body(Stage::Write, LayoutMode::Wide);
        assert_eq!(body, vec2(1400.0, 778.0));
        assert_eq!(reference_body(Stage::Run, LayoutMode::Wide), vec2(1400.0, 748.0));
        let write = default_dock(DockKind::of(Stage::Write), body, LayoutMode::Wide);
        assert_eq!(leaves(&write), vec![vec![Tab::Editor], WRITE_SIDE.to_vec()]);
        let run =
            default_dock(DockKind::of(Stage::Run), reference_body(Stage::Run, LayoutMode::Wide), LayoutMode::Wide);
        assert_eq!(leaf_of(&run, Tab::Code), vec![Tab::Code]);
        assert_eq!(leaf_of(&run, Tab::Machine), RUN_TOP.to_vec());
        assert_eq!(leaf_of(&run, Tab::Fpu), RUN_BOTTOM.to_vec());
        assert_eq!(leaf_of(&run, Tab::Messages), RUN_CONSOLE.to_vec());
        let compact = default_dock(DockKind::RUN_COMPACT, vec2(992.0, 616.0), LayoutMode::Compact);
        assert_eq!(leaves(&compact), vec![vec![Tab::Code], RUN_MERGED.to_vec()]);
        for dock in [&write, &run, &compact] {
            for (_, leaf) in dock.iter_leaves() {
                assert_eq!(leaf.tab_bar_hidden, leaf.tabs[0].is_primary());
                assert_eq!(leaf.active, TabIndex(0), "the first tab of every leaf is in front");
            }
        }
    }

    /// The fractions give the board's px at the reference body.
    #[test]
    fn fractions_come_from_the_px_targets() {
        let (gap, w, h) = (16.0, 1400.0, 748.0);
        let right = |f: f32| w - (w * f + gap / 2.0);
        assert!((right(fraction_second(560.0, w, gap)) - 560.0).abs() < 0.01);
        let top = fraction_first(330.0, h, gap) * h - gap / 2.0;
        assert!((top - 330.0).abs() < 0.01);
        let bottom = h - (fraction_first(330.0, h, gap) * h + gap / 2.0);
        assert!((bottom - 402.0).abs() < 0.01);
        let console = h - (fraction_second(196.0, h, gap) * h + gap / 2.0);
        assert!((console - 196.0).abs() < 0.01);
        assert_eq!(fraction_second(5000.0, w, gap), 0.05, "clamped");
    }

    #[test]
    fn place_keeps_the_default_order_and_builds_missing_leaves() {
        let kind = DockKind::of(Stage::Run);
        let mut dock = default_dock(kind, reference_body(Stage::Run, LayoutMode::Wide), LayoutMode::Wide);
        let path = dock.find_tab(&Tab::Cp0).unwrap();
        dock.remove_tab(path);
        place(&mut dock, kind, Tab::Cp0, LayoutMode::Wide, false);
        assert_eq!(leaf_of(&dock, Tab::Cp0), RUN_BOTTOM.to_vec());
        let path = dock.find_tab(&Tab::Registers).unwrap();
        assert_eq!(dock.leaf(path.node_path()).unwrap().active, TabIndex(0), "not activated");
        // Optional tabs go last.
        place(&mut dock, kind, Tab::Keyboard, LayoutMode::Wide, true);
        assert_eq!(leaf_of(&dock, Tab::Keyboard).last(), Some(&Tab::Keyboard));
        // With the whole console dock gone, the console comes back below the Code view.
        for tab in RUN_CONSOLE {
            let path = dock.find_tab(&tab).unwrap();
            dock.remove_tab(path);
        }
        place(&mut dock, kind, Tab::Messages, LayoutMode::Wide, true);
        place(&mut dock, kind, Tab::Console, LayoutMode::Wide, false);
        assert_eq!(leaf_of(&dock, Tab::Console), RUN_CONSOLE.to_vec());
        let code = dock.main_surface().find_tab(&Tab::Code).unwrap().0;
        let console = dock.main_surface().find_tab(&Tab::Console).unwrap().0;
        assert_eq!(code.parent(), console.parent(), "split from the Code leaf");
        assert!(code.is_left(), "the console is below the code");
    }
}
