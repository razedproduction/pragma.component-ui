//! The virtualized list and the tree with lazy children (DECISIONS.md #66).
//!
//! A [`virtual_list`](crate::ImWidgets::virtual_list) of fixed-height rows builds only the rows
//! in view (plus a small margin): a spacer above them stands for the rows scrolled past, one
//! below for the rest, so a log of 100 000 lines costs the same per frame as one of 30. The
//! [`tree_view`](crate::ImWidgets::tree_view) flattens the expanded part of a [`TreeModel`] into
//! such a list; it asks the model for an item's children only while the item is expanded.

use core::ops::Range;
use core::panic::Location;
use std::collections::BTreeSet;
use std::sync::Arc;

use pragma_ui_runtime::core::geometry::Vec2;
use pragma_ui_runtime::core::id::NodeId;
use pragma_ui_runtime::core::input::{Key, PointerButton};
use pragma_ui_runtime::core::tree::NodeKind;
use pragma_ui_runtime::style::{StateFlags, Style, StyleRules};
use pragma_ui_runtime::{Im, Ui};

use crate::behaviors::{ItemInput, ScrollBarDrag};
use crate::styles;

/// Rows built beyond each edge of the view.
const OVERSCAN: usize = 2;

/// What a virtualized list reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ListResponse {
    /// The scrolling node.
    pub node: NodeId,
    /// The rows built this frame.
    pub built: Range<usize>,
    /// The vertical scroll offset in logical pixels.
    pub scroll: f64,
    /// The height of all rows in logical pixels.
    pub content_height: f64,
    /// The height of the view in logical pixels (from the previous layout).
    pub view_height: f32,
}

impl ListResponse {
    /// Whether the view shows the last row (to keep a log following its end).
    #[must_use]
    pub fn at_end(&self) -> bool {
        self.scroll + f64::from(self.view_height) + 1.0 >= self.content_height
    }
}

/// Scrolls a list so that its last row is in view (a log following new lines).
pub fn scroll_list_to_end(ui: &mut Ui, list: &ListResponse) {
    let end = (list.content_height - f64::from(list.view_height)).max(0.0);
    let _ = ui.set_scroll_offset(list.node, [0.0, end]);
}

fn spacer(im: &mut Im<'_>, height: f32) {
    let n = im.node();
    let rules = Arc::new(StyleRules::new(
        Style::new().height(height.max(0.0)).shrink(0.0),
    ));
    im.style(n, &rules);
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub(crate) fn virtual_list(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    rows: usize,
    row_height: f32,
    mut row: impl FnMut(&mut Im<'_>, usize, NodeId),
) -> ListResponse {
    let s = styles(im);
    let row_height = if row_height.is_finite() && row_height >= 1.0 {
        row_height
    } else {
        s.theme.row_height
    };
    let node = im.node_at(NodeKind::Element, at);
    im.style(node, &s.list);
    im.attach_once(node, ScrollBarDrag::default);
    let view_height = im
        .ui()
        .rect(node)
        .map_or(im.ui().viewport().height, |r| r.height());
    let content_height = rows as f64 * f64::from(row_height);
    let max_scroll = (content_height - f64::from(view_height)).max(0.0);
    let scroll = im.ui().scroll_offset(node)[1].clamp(0.0, max_scroll);
    let first = ((scroll / f64::from(row_height)).floor() as usize).saturating_sub(OVERSCAN);
    let visible = (f64::from(view_height) / f64::from(row_height)).ceil() as usize;
    let first = first.min(rows);
    let end = first
        .saturating_add(visible)
        .saturating_add(OVERSCAN.saturating_mul(2))
        .saturating_add(1)
        .min(rows);
    let mut row_rules = *s.list_row;
    row_rules.base = row_rules.base.height(row_height);
    let row_rules = Arc::new(row_rules);
    im.children(node, |im| {
        spacer(im, first as f32 * row_height);
        for i in first..end {
            let r = im.id(("row", i)).node();
            im.style(r, &row_rules);
            im.children(r, |im| row(im, i, r));
        }
        spacer(im, rows.saturating_sub(end) as f32 * row_height);
    });
    ListResponse {
        node,
        built: first..end,
        scroll,
        content_height,
        view_height,
    }
}

/// An item of a [`TreeModel`]: an id the model chooses, stable while the item exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TreeItem(pub u64);

/// The data a [`tree_view`](crate::ImWidgets::tree_view) shows. Children are asked for lazily:
/// [`children`](Self::children) is called only for expanded items, every frame they are in the
/// flattened view.
pub trait TreeModel {
    /// The top-level items, in order.
    fn roots(&mut self, out: &mut Vec<TreeItem>);
    /// The children of `item`, in order: called only while it is expanded.
    fn children(&mut self, item: TreeItem, out: &mut Vec<TreeItem>);
    /// Whether `item` may have children (it shows an expander).
    fn has_children(&self, item: TreeItem) -> bool;
    /// The text of `item`.
    fn label(&self, item: TreeItem) -> String;
}

/// A tree view's expanded items and selection, kept by the caller (it can be saved).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct TreeState {
    /// The expanded items.
    pub expanded: BTreeSet<TreeItem>,
    /// The selected item.
    pub selected: Option<TreeItem>,
}

impl TreeState {
    /// Nothing expanded or selected.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Expands or collapses `item`.
    pub fn set_expanded(&mut self, item: TreeItem, expanded: bool) {
        if expanded {
            self.expanded.insert(item);
        } else {
            self.expanded.remove(&item);
        }
    }

    /// Whether `item` is expanded.
    #[must_use]
    pub fn is_expanded(&self, item: TreeItem) -> bool {
        self.expanded.contains(&item)
    }
}

/// What a tree view reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TreeResponse {
    /// The list.
    pub list: ListResponse,
    /// The item selected this frame (by a click or the keyboard).
    pub selected: Option<TreeItem>,
    /// An item expanded (`true`) or collapsed this frame.
    pub toggled: Option<(TreeItem, bool)>,
    /// An item double-clicked or activated by Enter this frame.
    pub activated: Option<TreeItem>,
    /// An item clicked with the secondary button this frame, and where (logical pixels): open a
    /// context menu there.
    pub context_menu: Option<(TreeItem, Vec2)>,
    /// The rows shown (expanded items' descendants included).
    pub rows: usize,
}

/// The most rows a tree view flattens: deeper or larger expansions are cut off.
pub const TREE_ROW_LIMIT: usize = 1_000_000;
/// The deepest level a tree view descends to.
pub const TREE_DEPTH_LIMIT: usize = 256;

/// Flattens the expanded part of the model: (item, depth, has children).
fn flatten(model: &mut dyn TreeModel, state: &TreeState, out: &mut Vec<(TreeItem, u16, bool)>) {
    let mut roots = Vec::new();
    model.roots(&mut roots);
    // A stack of pending siblings, deepest last.
    let mut stack: Vec<(std::vec::IntoIter<TreeItem>, u16)> = vec![(roots.into_iter(), 0)];
    let mut children = Vec::new();
    while let Some((iter, depth)) = stack.last_mut() {
        let depth = *depth;
        let Some(item) = iter.next() else {
            stack.pop();
            continue;
        };
        if out.len() >= TREE_ROW_LIMIT {
            break;
        }
        let has = model.has_children(item);
        out.push((item, depth, has));
        if has && state.is_expanded(item) && usize::from(depth) < TREE_DEPTH_LIMIT {
            children.clear();
            model.children(item, &mut children);
            stack.push((
                core::mem::take(&mut children).into_iter(),
                depth.saturating_add(1),
            ));
        }
    }
}

#[allow(clippy::too_many_lines)]
pub(crate) fn tree_view(
    im: &mut Im<'_>,
    at: &'static Location<'static>,
    state: &mut TreeState,
    model: &mut dyn TreeModel,
) -> TreeResponse {
    let s = styles(im);
    let mut rows = Vec::new();
    flatten(model, state, &mut rows);
    let frame = im.frame();
    let indent = s.theme.indent;
    let mut selected = None;
    let mut toggled = None;
    let mut activated = None;
    let mut context_menu = None;
    let mut step: Option<(usize, Key)> = None;
    let current = state.selected;
    let mut row_nodes: Vec<(usize, NodeId)> = Vec::new();
    let list = virtual_list(im, at, rows.len(), s.theme.row_height, |im, i, row| {
        let Some(&(item, depth, has)) = rows.get(i) else {
            return;
        };
        im.focusable(row);
        im.attach_once(row, ItemInput::default);
        let open = state.is_expanded(item);
        im.state(row, StateFlags::CHECKED, current == Some(item));
        row_nodes.push((i, row));
        let pad = im.node();
        let pad_rules = Arc::new(StyleRules::new(
            Style::new().width(f32::from(depth) * indent).shrink(0.0),
        ));
        im.style(pad, &pad_rules);
        let icon = im.node();
        if has {
            im.style(icon, &s.tree_toggle);
            im.state(icon, StateFlags::CHECKED, open);
        } else {
            im.style(icon, &s.tree_leaf);
        }
        let t = im.text_node();
        im.style(t, &s.row_text);
        im.text(t, &model.label(item));
        let input = im.behavior::<ItemInput>(row).cloned().unwrap_or_default();
        if let Some(c) = input.clicked(frame) {
            let toggle_x = im
                .ui()
                .rect(icon)
                .map_or(f32::NEG_INFINITY, |r| r.max.x + 2.0);
            match c.button {
                PointerButton::Primary => {
                    if has && (c.position.x <= toggle_x || c.count >= 2) {
                        toggled = Some((item, !open));
                    }
                    if c.count >= 2 {
                        activated = Some(item);
                    }
                    selected = Some(item);
                }
                PointerButton::Secondary => {
                    selected = Some(item);
                    context_menu = Some((item, c.position));
                }
                _ => {}
            }
        }
        if let Some(k) = input.key(frame) {
            step = Some((i, k));
        }
    });
    // Keyboard: up and down move the selection, right expands, left collapses or goes to the
    // parent.
    if let Some((i, key)) = step
        && let Some(&(item, depth, has)) = rows.get(i)
    {
        let open = state.is_expanded(item);
        let target = match key {
            Key::ArrowUp => i.checked_sub(1),
            Key::ArrowDown => Some(i.saturating_add(1)).filter(|&j| j < rows.len()),
            Key::Home => (!rows.is_empty()).then_some(0),
            Key::End => rows.len().checked_sub(1),
            Key::ArrowRight if has && !open => {
                toggled = Some((item, true));
                None
            }
            Key::ArrowRight if has => Some(i.saturating_add(1)).filter(|&j| j < rows.len()),
            Key::ArrowLeft if has && open => {
                toggled = Some((item, false));
                None
            }
            Key::ArrowLeft => rows
                .get(..i)
                .and_then(|before| before.iter().rposition(|r| r.1 < depth)),
            _ => None,
        };
        if let Some(j) = target
            && let Some(&(t, _, _)) = rows.get(j)
        {
            selected = Some(t);
            if let Some(&(_, n)) = row_nodes.iter().find(|(r, _)| *r == j) {
                im.ui_mut().focus(Some(n), true);
            }
            // Keep the selected row in view.
            #[allow(clippy::cast_precision_loss)]
            let y = j as f64 * f64::from(s.theme.row_height);
            let h = f64::from(list.view_height);
            let row_h = f64::from(s.theme.row_height);
            let scroll = if y < list.scroll {
                Some(y)
            } else if y + row_h > list.scroll + h {
                Some(y + row_h - h)
            } else {
                None
            };
            if let Some(y) = scroll {
                let _ = im.ui_mut().set_scroll_offset(list.node, [0.0, y]);
            }
        }
    }
    if let Some((item, open)) = toggled {
        state.set_expanded(item, open);
    }
    if let Some(item) = selected {
        state.selected = Some(item);
    }
    TreeResponse {
        list,
        selected,
        toggled,
        activated,
        context_menu,
        rows: rows.len(),
    }
}
