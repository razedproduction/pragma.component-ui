//! Docking within a root: splits and tabs, tabs dragged between docks, the layout as data
//! (DECISIONS.md #68).
//!
//! A [`DockLayout`] is a plain tree — [`DockNode::Split`] (an axis, a ratio, two children) and
//! [`DockNode::Tabs`] (tab ids and the active one) — owned by the application, compared with
//! `==`, cloned for undo, and saved and loaded as text ([`DockLayout::to_text`],
//! [`DockLayout::from_text`]). The [`dock`](crate::ImWidgets::dock) widget draws it, and changes
//! it when the user activates a tab, drags a splitter or drops a tab: on another dock's tab bar
//! or center (it joins those tabs) or near an edge (that dock splits). Tabs are the
//! application's ids; it gives their titles and builds their content.
//!
//! ```
//! use pragma_ui_widgets::dock::{Axis, DockLayout, DockNode, DropZone, TabId};
//!
//! let (scene, hierarchy, log) = (TabId(1), TabId(2), TabId(3));
//! let mut layout = DockLayout::new(DockNode::split(
//!     Axis::Horizontal,
//!     0.25,
//!     DockNode::tabs(&[hierarchy]),
//!     DockNode::split(Axis::Vertical, 0.7, DockNode::tabs(&[scene]), DockNode::tabs(&[log])),
//! ));
//! // The log dropped on the hierarchy's dock joins its tabs.
//! let target = layout.find(hierarchy).unwrap();
//! assert!(layout.drop_tab(log, &target, DropZone::Center));
//! assert_eq!(layout.find(log), layout.find(hierarchy));
//! let saved = layout.to_text();
//! assert_eq!(DockLayout::from_text(&saved).unwrap(), layout);
//! ```

use core::fmt::Write as _;
use core::panic::Location;
use std::sync::Arc;

use pragma_ui_runtime::core::geometry::{Rect, Vec2};
use pragma_ui_runtime::core::hash::stable_hash;
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::PointerButton;
use pragma_ui_runtime::core::tree::NodeKind;
use pragma_ui_runtime::style::{StateFlags, StyleRules};
use pragma_ui_runtime::{DragPhase, Im};

use crate::behaviors::ItemInput;
use crate::{ThemeStyles, styles, text_child};

/// A tab: an id the application chooses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(pub u64);

/// How a split places its children.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Axis {
    /// Side by side: first left.
    #[default]
    Horizontal,
    /// Stacked: first on top.
    Vertical,
}

/// A node of a [`DockLayout`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum DockNode {
    /// Two docks side by side or stacked.
    Split {
        /// The axis.
        axis: Axis,
        /// The first child's share of the space, `0.05..=0.95`.
        ratio: f32,
        /// The first (left or top) child.
        first: Box<DockNode>,
        /// The second child.
        second: Box<DockNode>,
    },
    /// A dock: tabs, one shown.
    Tabs {
        /// The tabs, in order.
        tabs: Vec<TabId>,
        /// The index of the shown tab.
        active: usize,
    },
}

impl DockNode {
    /// A dock of `tabs`, the first shown.
    #[must_use]
    pub fn tabs(tabs: &[TabId]) -> Self {
        Self::Tabs {
            tabs: tabs.to_vec(),
            active: 0,
        }
    }

    /// A split.
    #[must_use]
    pub fn split(axis: Axis, ratio: f32, first: Self, second: Self) -> Self {
        Self::Split {
            axis,
            ratio: clamp_ratio(ratio),
            first: Box::new(first),
            second: Box::new(second),
        }
    }

    fn child(&self, side: u8) -> Option<&Self> {
        match self {
            Self::Split { first, second, .. } => Some(if side == 0 { first } else { second }),
            Self::Tabs { .. } => None,
        }
    }

    fn child_mut(&mut self, side: u8) -> Option<&mut Self> {
        match self {
            Self::Split { first, second, .. } => Some(if side == 0 { first } else { second }),
            Self::Tabs { .. } => None,
        }
    }

    fn is_empty_tabs(&self) -> bool {
        matches!(self, Self::Tabs { tabs, .. } if tabs.is_empty())
    }
}

fn clamp_ratio(r: f32) -> f32 {
    if r.is_finite() {
        r.clamp(0.05, 0.95)
    } else {
        0.5
    }
}

/// Where in a dock a dragged tab is dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DropZone {
    /// Into its tabs.
    Center,
    /// A new dock on the left half.
    Left,
    /// On the right half.
    Right,
    /// On the top half.
    Top,
    /// On the bottom half.
    Bottom,
}

/// A path from the root of a [`DockLayout`]: 0 for a split's first child, 1 for its second.
pub type DockPath = Vec<u8>;

/// Why a saved layout could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DockError {
    /// The first line is not `pragma-dock 1`.
    Version,
    /// A line that is not a node, at this line number (1-based).
    Syntax(usize),
    /// The layout ends before every split has two children.
    Truncated,
    /// More nesting than [`DOCK_DEPTH_LIMIT`].
    TooDeep,
    /// Lines after the root's last node.
    Trailing(usize),
}

impl core::fmt::Display for DockError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Version => f.write_str("not a dock layout of version 1"),
            Self::Syntax(n) => write!(f, "line {n} is not a dock node"),
            Self::Truncated => f.write_str("the dock layout ends early"),
            Self::TooDeep => write!(f, "splits nested deeper than {DOCK_DEPTH_LIMIT}"),
            Self::Trailing(n) => write!(f, "line {n} follows the root node"),
        }
    }
}

impl std::error::Error for DockError {}

/// The deepest split nesting a saved layout may have.
pub const DOCK_DEPTH_LIMIT: usize = 64;

/// A docking layout: a tree of splits and tabbed docks. Plain data: compare it, clone it, save
/// it as text.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DockLayout {
    /// The root.
    pub root: DockNode,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self::new(DockNode::tabs(&[]))
    }
}

impl DockLayout {
    /// A layout with `root`.
    #[must_use]
    pub const fn new(root: DockNode) -> Self {
        Self { root }
    }

    /// The node at `path`.
    #[must_use]
    pub fn node(&self, path: &[u8]) -> Option<&DockNode> {
        path.iter().try_fold(&self.root, |n, &side| n.child(side))
    }

    fn node_mut(&mut self, path: &[u8]) -> Option<&mut DockNode> {
        path.iter()
            .try_fold(&mut self.root, |n, &side| n.child_mut(side))
    }

    /// The path of the dock holding `tab`.
    #[must_use]
    pub fn find(&self, tab: TabId) -> Option<DockPath> {
        let mut stack: Vec<(&DockNode, DockPath)> = vec![(&self.root, Vec::new())];
        while let Some((n, path)) = stack.pop() {
            match n {
                DockNode::Tabs { tabs, .. } if tabs.contains(&tab) => return Some(path),
                DockNode::Tabs { .. } => {}
                DockNode::Split { first, second, .. } => {
                    let mut a = path.clone();
                    a.push(0);
                    let mut b = path;
                    b.push(1);
                    stack.push((second, b));
                    stack.push((first, a));
                }
            }
        }
        None
    }

    /// Every tab, in layout order.
    #[must_use]
    pub fn all_tabs(&self) -> Vec<TabId> {
        let mut out = Vec::new();
        let mut stack = vec![&self.root];
        while let Some(n) = stack.pop() {
            match n {
                DockNode::Tabs { tabs, .. } => out.extend_from_slice(tabs),
                DockNode::Split { first, second, .. } => {
                    stack.push(second);
                    stack.push(first);
                }
            }
        }
        out
    }

    /// Shows `tab` in its dock.
    pub fn activate(&mut self, tab: TabId) -> bool {
        let Some(path) = self.find(tab) else {
            return false;
        };
        if let Some(DockNode::Tabs { tabs, active }) = self.node_mut(&path)
            && let Some(i) = tabs.iter().position(|&t| t == tab)
        {
            let changed = *active != i;
            *active = i;
            return changed;
        }
        false
    }

    /// Removes `tab`; a dock left empty is removed and its sibling takes the split's place.
    pub fn remove_tab(&mut self, tab: TabId) -> bool {
        let Some(path) = self.find(tab) else {
            return false;
        };
        if let Some(DockNode::Tabs { tabs, active }) = self.node_mut(&path) {
            tabs.retain(|&t| t != tab);
            *active = (*active).min(tabs.len().saturating_sub(1));
        }
        self.normalize();
        true
    }

    /// Removes empty docks (except an empty root) and clamps ratios and active indices.
    pub fn normalize(&mut self) {
        fn fix(n: &mut DockNode) {
            match n {
                DockNode::Tabs { tabs, active } => {
                    *active = (*active).min(tabs.len().saturating_sub(1));
                }
                DockNode::Split {
                    ratio,
                    first,
                    second,
                    ..
                } => {
                    *ratio = clamp_ratio(*ratio);
                    fix(first);
                    fix(second);
                    let keep = if first.is_empty_tabs() {
                        Some(core::mem::replace(&mut **second, DockNode::tabs(&[])))
                    } else if second.is_empty_tabs() {
                        Some(core::mem::replace(&mut **first, DockNode::tabs(&[])))
                    } else {
                        None
                    };
                    if let Some(k) = keep {
                        *n = k;
                    }
                }
            }
        }
        fix(&mut self.root);
    }

    /// Moves `tab` into the dock at `target` (a path in the layout as it is now): into its tabs
    /// ([`DropZone::Center`]), or into a new dock splitting it on a side. Returns whether the
    /// layout changed (dropping a dock's only tab on its own edge changes nothing).
    pub fn drop_tab(&mut self, tab: TabId, target: &[u8], zone: DropZone) -> bool {
        let Some(from) = self.find(tab) else {
            return false;
        };
        let Some(DockNode::Tabs {
            tabs: target_tabs, ..
        }) = self.node(target)
        else {
            return false;
        };
        if from == target && (zone != DropZone::Center && target_tabs.len() <= 1) {
            return false;
        }
        // A placeholder keeps every path valid while the tab is inserted.
        let placeholder = TabId(u64::MAX);
        if let Some(DockNode::Tabs { tabs, .. }) = self.node_mut(&from) {
            for t in tabs.iter_mut().filter(|t| **t == tab) {
                *t = placeholder;
            }
        }
        let Some(node) = self.node_mut(target) else {
            return false;
        };
        match zone {
            DropZone::Center => {
                if let DockNode::Tabs { tabs, active } = node {
                    tabs.push(tab);
                    *active = tabs.len().saturating_sub(1);
                }
            }
            side => {
                let old = core::mem::replace(node, DockNode::tabs(&[]));
                let new = DockNode::tabs(&[tab]);
                *node = match side {
                    DropZone::Left => DockNode::split(Axis::Horizontal, 0.5, new, old),
                    DropZone::Right => DockNode::split(Axis::Horizontal, 0.5, old, new),
                    DropZone::Top => DockNode::split(Axis::Vertical, 0.5, new, old),
                    _ => DockNode::split(Axis::Vertical, 0.5, old, new),
                };
            }
        }
        // Remove the placeholder wherever it went.
        if let Some(path) = self.find(placeholder)
            && let Some(DockNode::Tabs { tabs, active }) = self.node_mut(&path)
        {
            let at = tabs.iter().position(|&t| t == placeholder);
            tabs.retain(|&t| t != placeholder);
            if let Some(at) = at
                && at < *active
            {
                *active = active.saturating_sub(1);
            }
        }
        self.normalize();
        true
    }

    /// The layout as text, one node per line in pre-order:
    ///
    /// ```text
    /// pragma-dock 1
    /// split h 0.250
    /// tabs 2 0
    /// split v 0.700
    /// tabs 1 0
    /// tabs 3,4 1
    /// ```
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::from("pragma-dock 1\n");
        let mut stack = vec![&self.root];
        while let Some(n) = stack.pop() {
            match n {
                DockNode::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => {
                    let a = if *axis == Axis::Horizontal { 'h' } else { 'v' };
                    let _ = writeln!(out, "split {a} {ratio:.3}");
                    stack.push(second);
                    stack.push(first);
                }
                DockNode::Tabs { tabs, active } => {
                    let ids: Vec<String> = tabs.iter().map(|t| t.0.to_string()).collect();
                    let ids = if ids.is_empty() {
                        "-".to_owned()
                    } else {
                        ids.join(",")
                    };
                    let _ = writeln!(out, "tabs {ids} {active}");
                }
            }
        }
        out
    }

    /// Reads a layout written by [`to_text`](Self::to_text).
    ///
    /// # Errors
    ///
    /// [`DockError`] for a wrong version line, a malformed or missing node, too deep a nesting,
    /// or lines after the root.
    pub fn from_text(text: &str) -> Result<Self, DockError> {
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(i, l)| (i.saturating_add(1), l.trim()))
            .filter(|(_, l)| !l.is_empty());
        if lines.next().map(|(_, l)| l) != Some("pragma-dock 1") {
            return Err(DockError::Version);
        }
        let root = parse_node(&mut lines, 0)?;
        if let Some((n, _)) = lines.next() {
            return Err(DockError::Trailing(n));
        }
        let mut layout = Self::new(root);
        layout.normalize();
        Ok(layout)
    }
}

fn parse_node<'a>(
    lines: &mut impl Iterator<Item = (usize, &'a str)>,
    depth: usize,
) -> Result<DockNode, DockError> {
    if depth > DOCK_DEPTH_LIMIT {
        return Err(DockError::TooDeep);
    }
    let (n, line) = lines.next().ok_or(DockError::Truncated)?;
    let mut words = line.split_ascii_whitespace();
    match (words.next(), words.next(), words.next(), words.next()) {
        (Some("split"), Some(a), Some(r), None) => {
            let axis = match a {
                "h" => Axis::Horizontal,
                "v" => Axis::Vertical,
                _ => return Err(DockError::Syntax(n)),
            };
            let ratio: f32 = r.parse().map_err(|_| DockError::Syntax(n))?;
            let first = parse_node(lines, depth.saturating_add(1))?;
            let second = parse_node(lines, depth.saturating_add(1))?;
            Ok(DockNode::split(axis, ratio, first, second))
        }
        (Some("tabs"), Some(ids), Some(active), None) => {
            let tabs = if ids == "-" {
                Vec::new()
            } else {
                ids.split(',')
                    .map(|t| t.parse().map(TabId).map_err(|_| DockError::Syntax(n)))
                    .collect::<Result<Vec<_>, _>>()?
            };
            let active = active.parse().map_err(|_| DockError::Syntax(n))?;
            Ok(DockNode::Tabs { tabs, active })
        }
        _ => Err(DockError::Syntax(n)),
    }
}

// -------------------------------------------------------------------------------------------
// The widget.

/// What a dock widget reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DockResponse {
    /// The layout changed this frame (a tab activated, a splitter dragged, a tab dropped).
    pub changed: bool,
    /// A tab dropped this frame, and where.
    pub dropped: Option<(TabId, DockPath, DropZone)>,
    /// The tab being dragged.
    pub dragging: Option<TabId>,
    /// The tab shown in each dock, with its content rectangle (logical pixels, from the previous
    /// layout).
    pub shown: Vec<(TabId, Rect)>,
    /// Each tab's node in its tab bar (for tooltips, context menus, tests).
    pub tab_nodes: Vec<(TabId, NodeId)>,
    /// Each splitter's node, with the path of its split.
    pub splitters: Vec<(DockPath, NodeId)>,
}

/// A dock's state between frames (a resource, per dock widget).
#[derive(Debug, Default)]
struct DockMemory {
    docks: Vec<(u64, DockFrame)>,
}

#[derive(Debug, Default, Clone)]
struct DockFrame {
    /// Each dock's path, rectangle and tab bar rectangle.
    leaves: Vec<(DockPath, Rect, Rect)>,
}

/// Where a point drops: the dock under it and the zone.
fn drop_target(leaves: &[(DockPath, Rect, Rect)], p: Vec2) -> Option<(DockPath, DropZone, Rect)> {
    let (path, rect, bar) = leaves.iter().find(|(_, r, _)| r.contains(p))?;
    if bar.contains(p) {
        return Some((path.clone(), DropZone::Center, *rect));
    }
    let (w, h) = (rect.width().max(1.0), rect.height().max(1.0));
    let (rx, ry) = ((p.x - rect.min.x) / w, (p.y - rect.min.y) / h);
    let edges = [
        (rx, DropZone::Left),
        (1.0 - rx, DropZone::Right),
        (ry, DropZone::Top),
        (1.0 - ry, DropZone::Bottom),
    ];
    let (d, zone) = edges
        .iter()
        .copied()
        .fold((f32::INFINITY, DropZone::Center), |a, b| {
            if b.0 < a.0 { b } else { a }
        });
    let zone = if d < 0.25 { zone } else { DropZone::Center };
    let (min, max) = (rect.min, rect.max);
    let (cx, cy) = (rect.center().x, rect.center().y);
    let hint = match zone {
        DropZone::Left => Rect::new(min, Vec2::new(cx, max.y)),
        DropZone::Right => Rect::new(Vec2::new(cx, min.y), max),
        DropZone::Top => Rect::new(min, Vec2::new(max.x, cy)),
        DropZone::Bottom => Rect::new(Vec2::new(min.x, cy), max),
        _ => *rect,
    };
    Some((path.clone(), zone, hint))
}

enum Action {
    Activate(TabId),
    Ratio(DockPath, f32),
    Drop(TabId, Vec2),
}

struct Build<'a, 'f> {
    s: &'a ThemeStyles,
    title: &'a dyn Fn(TabId) -> String,
    content: &'a mut (dyn FnMut(&mut Im<'_>, TabId) + 'f),
    actions: Vec<Action>,
    leaves: Vec<(DockPath, NodeId, NodeId)>,
    dragging: Option<(TabId, Vec2)>,
    shown: Vec<(TabId, NodeId)>,
    tab_nodes: Vec<(TabId, NodeId)>,
    splitters: Vec<(DockPath, NodeId)>,
}

fn grown(base: &StyleRules, grow: f32) -> Arc<StyleRules> {
    let mut r = *base;
    r.base = r.base.grow(grow).basis(0.0).min_width(0.0).min_height(0.0);
    Arc::new(r)
}

#[allow(clippy::too_many_lines)]
fn build_node(
    im: &mut Im<'_>,
    b: &mut Build<'_, '_>,
    node: &DockNode,
    path: &mut DockPath,
    grow: f32,
) {
    let frame = im.frame();
    match node {
        DockNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let n = im.id(("split", path.as_slice())).node();
            let base = if *axis == Axis::Horizontal {
                &b.s.dock_split_row
            } else {
                &b.s.dock_split_column
            };
            im.style(n, &grown(base, grow));
            im.children(n, |im| {
                path.push(0);
                build_node(im, b, first, path, *ratio);
                path.pop();
                let handle = im.node();
                let rules = if *axis == Axis::Horizontal {
                    &b.s.splitter_vertical
                } else {
                    &b.s.splitter_horizontal
                };
                im.style(handle, rules);
                im.attach_once(handle, ItemInput::default);
                b.splitters.push((path.clone(), handle));
                if let Some(d) = im
                    .behavior::<ItemInput>(handle)
                    .and_then(|i| i.dragged(frame))
                    && let Some(r) = im.ui().rect(n)
                {
                    let (delta, size) = if *axis == Axis::Horizontal {
                        (d.delta.x, r.width())
                    } else {
                        (d.delta.y, r.height())
                    };
                    let size = (size - b.s.theme.splitter).max(1.0);
                    b.actions.push(Action::Ratio(
                        path.clone(),
                        clamp_ratio(ratio + delta / size),
                    ));
                }
                path.push(1);
                build_node(im, b, second, path, 1.0 - *ratio);
                path.pop();
            });
        }
        DockNode::Tabs { tabs, active } => {
            let leaf = im.id(("dock", path.as_slice())).node();
            im.style(leaf, &grown(&b.s.dock_leaf, grow));
            let shown = tabs.get(*active).or_else(|| tabs.first()).copied();
            im.children(leaf, |im| {
                let bar = im.node();
                im.style(bar, &b.s.tab_bar);
                im.children(bar, |im| {
                    for &tab in tabs {
                        let t = im.id(("tab", tab.0)).node();
                        im.style(t, &b.s.tab);
                        im.focusable(t);
                        im.attach_once(t, ItemInput::default);
                        b.tab_nodes.push((tab, t));
                        im.state(t, StateFlags::CHECKED, Some(tab) == shown);
                        text_child(im, t, &b.s.tab_text, &(b.title)(tab));
                        let input = im.behavior::<ItemInput>(t).cloned().unwrap_or_default();
                        if let Some(c) = input.clicked(frame)
                            && c.button == PointerButton::Primary
                        {
                            b.actions.push(Action::Activate(tab));
                        }
                        if let Some(d) = input.dragged(frame)
                            && d.phase == DragPhase::End
                        {
                            b.actions.push(Action::Drop(tab, d.position));
                        } else if let Some(d) = input.dragging() {
                            b.dragging = Some((tab, d.position));
                        }
                    }
                });
                b.leaves.push((path.clone(), leaf, bar));
                if let Some(tab) = shown {
                    let content = im.id(("content", tab.0)).node();
                    im.style(content, &b.s.dock_content);
                    b.shown.push((tab, content));
                    im.children(content, |im| (b.content)(im, tab));
                }
            });
        }
    }
}

pub(crate) fn dock(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    layout: &mut DockLayout,
    title: &dyn Fn(TabId) -> String,
    content: &mut dyn FnMut(&mut Im<'_>, TabId),
) -> DockResponse {
    let s = styles(im);
    let root = im.node_at(NodeKind::Element, at);
    im.style(root, &s.dock);
    let key = stable_hash(&pragma_ui_runtime::core::id::UiId::to_bits(root));
    let mut b = Build {
        s: &s,
        title,
        content,
        actions: Vec::new(),
        leaves: Vec::new(),
        dragging: None,
        shown: Vec::new(),
        tab_nodes: Vec::new(),
        splitters: Vec::new(),
    };
    let previous = im
        .ui()
        .resource::<DockMemory>()
        .and_then(|m| m.docks.iter().find(|d| d.0 == key))
        .map(|d| d.1.clone())
        .unwrap_or_default();
    let tree = layout.root.clone();
    im.children(root, |im| {
        let mut path = Vec::new();
        build_node(im, &mut b, &tree, &mut path, 1.0);
        // The drop hint and the dragged tab's ghost, over the docks.
        if let Some((tab, p)) = b.dragging {
            let origin = im.ui().rect(root).map_or(Vec2::ZERO, |r| r.min);
            if let Some((_, _, hint)) = drop_target(&previous.leaves, p) {
                let h = im.node();
                let rules = Arc::new({
                    let mut r = *s.drop_hint;
                    r.base = r.base.absolute(
                        Some(hint.min.y - origin.y),
                        None,
                        None,
                        Some(hint.min.x - origin.x),
                    );
                    r.base = r.base.size(hint.width(), hint.height());
                    r
                });
                im.style(h, &rules);
            }
            let g = im.node();
            let rules = Arc::new({
                let mut r = *s.drag_ghost;
                r.base = r.base.absolute(
                    Some(p.y - origin.y + 10.0),
                    None,
                    None,
                    Some(p.x - origin.x + 12.0),
                );
                r
            });
            im.style(g, &rules);
            text_child(im, g, &s.tab_text, &title(tab));
        }
    });
    let Build {
        actions,
        leaves,
        dragging,
        shown,
        tab_nodes,
        splitters,
        ..
    } = b;
    let ui = im.ui();
    let frame_state = DockFrame {
        leaves: leaves
            .iter()
            .filter_map(|(path, leaf, bar)| Some((path.clone(), ui.rect(*leaf)?, ui.rect(*bar)?)))
            .collect(),
    };
    let shown = shown
        .iter()
        .map(|(t, n)| (*t, ui.rect(*n).unwrap_or(Rect::ZERO)))
        .collect();
    let mut response = DockResponse {
        changed: false,
        dropped: None,
        dragging: dragging.map(|d| d.0),
        shown,
        tab_nodes,
        splitters,
    };
    for a in actions {
        match a {
            Action::Activate(tab) => response.changed |= layout.activate(tab),
            Action::Ratio(path, r) => {
                if let Some(DockNode::Split { ratio, .. }) = layout.node_mut(&path)
                    && *ratio != r
                {
                    *ratio = r;
                    response.changed = true;
                }
            }
            Action::Drop(tab, p) => {
                if let Some((path, zone, _)) = drop_target(&previous.leaves, p)
                    && layout.drop_tab(tab, &path, zone)
                {
                    response.changed = true;
                    response.dropped = Some((tab, path, zone));
                }
            }
        }
    }
    if let Some(m) = im.resource_or_insert_with(DockMemory::default) {
        match m.docks.iter_mut().find(|d| d.0 == key) {
            Some(d) => d.1 = frame_state,
            None => m.docks.push((key, frame_state)),
        }
    }
    response
}
