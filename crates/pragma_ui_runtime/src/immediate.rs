//! The immediate facade (`docs/architecture.md` §6, DECISIONS.md #17, #61).
//!
//! Code describes a panel every frame with calls; each call names a node by its **call site**
//! (`#[track_caller]` location plus the number of earlier calls from the same site in the same
//! parent, so loops work) or by an **explicit key** ([`Im::id`]). The facade **reconciles** the
//! calls against the nodes it made last frame: a known call reuses its node, a new call spawns
//! one, nodes are reordered to the call order, and nodes not called this frame are despawned.
//! Setting the same style or text as before changes nothing, so a frame whose calls produce the
//! same content does no layout and no tessellation.

use core::any::Any;
use core::hash::Hash;
use core::panic::Location;
use std::collections::HashMap;
use std::sync::Arc;

use crate::core::hash::{StableBuildHasher, StableHasher, stable_hash};
use crate::core::id::{NodeId, UiId};
use crate::core::tree::{NodeDesc, NodeKind};
use crate::nodes::NodeFlags;
use crate::style::{StateFlags, StyleRules};
use crate::{Behavior, Ui};

/// (parent, site, occurrence).
type ImKey = (u64, u64, u32);

/// The facade's memory between frames.
#[derive(Debug, Default)]
pub(crate) struct ImState {
    map: HashMap<ImKey, NodeId, StableBuildHasher>,
    frame: u64,
    sites: Vec<(u64, u32)>,
    doomed: Vec<NodeId>,
}

impl ImState {
    /// Forgets the key of a despawned node.
    pub(crate) fn forget(&mut self, key: ImKey, node: NodeId) {
        if self.map.get(&key) == Some(&node) {
            self.map.remove(&key);
        }
    }
}

/// An immediate-mode scope: calls in it build children of one parent (or roots).
///
/// ```
/// use pragma_ui_runtime::{Ui, UiInput, UiSettings};
/// use pragma_ui_runtime::core::geometry::Size;
/// use pragma_ui_runtime::pragma_core::jobs::{PoolConfig, ThreadPool};
/// use pragma_ui_runtime::style::{Style, StyleRules};
///
/// let pool = ThreadPool::new(PoolConfig::default().with_workers(1))?;
/// let mut ui = Ui::new(UiSettings::default())?;
/// let panel = std::sync::Arc::new(StyleRules::new(Style::new().column().padding(8.0)));
/// let input = UiInput::new(0.0, Size::new(640.0, 480.0));
/// let mut frame = |ui: &mut Ui, rows: usize| {
///     ui.frame_with(&pool, &input, |im| {
///         let root = im.id("debug").node();
///         im.style(root, &panel);
///         im.children(root, |im| {
///             for i in 0..rows {
///                 let label = im.text_node();
///                 im.text(label, &format!("row {i}"));
///             }
///         });
///     })
///     .map(|out| (out.report.counters().laid_out, out.report.counters().tessellated))
/// };
/// assert!(frame(&mut ui, 3)?.0 > 0);
/// assert_eq!(frame(&mut ui, 3)?, (0, 0)); // the same calls: no layout, no tessellation
/// frame(&mut ui, 2)?;
/// assert_eq!(ui.tree().len(), 3); // the root and two rows: the third was despawned
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Im<'u> {
    ui: &'u mut Ui,
    parent: Option<NodeId>,
    prev: Option<NodeId>,
    sites_base: usize,
    next_key: Option<u64>,
}

impl core::fmt::Debug for Im<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Im")
            .field("parent", &self.parent)
            .field("prev", &self.prev)
            .finish_non_exhaustive()
    }
}

fn site_of(location: &'static Location<'static>) -> u64 {
    let mut h = StableHasher::new();
    h.write_str(location.file());
    h.write_u32(location.line());
    h.write_u32(location.column());
    h.finish()
}

impl Ui {
    /// Runs an immediate closure with a scope at the top level (its nodes are roots).
    pub(crate) fn run_immediate(&mut self, f: impl FnOnce(&mut Im<'_>)) {
        self.im.frame = self.im.frame.wrapping_add(1);
        let base = self.im.sites.len();
        let mut im = Im {
            ui: self,
            parent: None,
            prev: None,
            sites_base: base,
            next_key: None,
        };
        f(&mut im);
        im.end_scope();
    }

    /// Stores a value of type `T` in the UI (a theme, a widget library's settings),
    /// returning the previous one.
    pub fn insert_resource<T: Any + Send>(&mut self, value: T) -> Option<T> {
        self.resources.insert(value)
    }

    /// The stored value of type `T`.
    #[must_use]
    pub fn resource<T: Any + Send>(&self) -> Option<&T> {
        self.resources.get()
    }

    /// The stored value of type `T`, mutably.
    pub fn resource_mut<T: Any + Send>(&mut self) -> Option<&mut T> {
        self.resources.get_mut()
    }

    /// Removes the stored value of type `T`.
    pub fn remove_resource<T: Any + Send>(&mut self) -> Option<T> {
        self.resources.remove()
    }
}

impl<'u> Im<'u> {
    /// The UI, to read anything.
    #[must_use]
    pub fn ui(&self) -> &Ui {
        self.ui
    }

    /// The UI, to change anything the facade does not wrap.
    pub fn ui_mut(&mut self) -> &mut Ui {
        self.ui
    }

    /// The parent of this scope's nodes (`None` at the top level).
    #[must_use]
    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }

    /// Gives the next call an explicit key instead of its call site: needed when the calls of
    /// one site change order between frames (a sorted list).
    pub fn id(&mut self, key: impl Hash) -> &mut Self {
        self.next_key = Some(stable_hash(&key) ^ 0x9e37_79b9_7f4a_7c15);
        self
    }

    /// An element node for this call.
    #[track_caller]
    pub fn node(&mut self) -> NodeId {
        self.node_of(NodeKind::Element, Location::caller())
    }

    /// A text node for this call.
    #[track_caller]
    pub fn text_node(&mut self) -> NodeId {
        self.node_of(NodeKind::Text, Location::caller())
    }

    /// A node of `kind` for this call.
    #[track_caller]
    pub fn node_kind(&mut self, kind: NodeKind) -> NodeId {
        self.node_of(kind, Location::caller())
    }

    /// A node for a call made at `location` (for widget functions that pass their caller's
    /// location on: `#[track_caller]` there, `Location::caller()` here).
    pub fn node_at(&mut self, kind: NodeKind, location: &'static Location<'static>) -> NodeId {
        self.node_of(kind, location)
    }

    fn node_of(&mut self, kind: NodeKind, location: &'static Location<'static>) -> NodeId {
        let site = self.next_key.take().unwrap_or_else(|| site_of(location));
        // The occurrence of this site in this scope.
        let im = &mut self.ui.im;
        let scope = im.sites.get_mut(self.sites_base..).unwrap_or_default();
        let occurrence = match scope.iter_mut().find(|(s, _)| *s == site) {
            Some((_, n)) => {
                *n = n.saturating_add(1);
                *n
            }
            None => {
                if im.sites.try_reserve(1).is_ok() {
                    im.sites.push((site, 0));
                }
                0
            }
        };
        let parent_bits = self.parent.map_or(u64::MAX, UiId::to_bits);
        let key = (parent_bits, site, occurrence);
        let existing = im.map.get(&key).copied().filter(|&n| {
            self.ui.tree.contains(n)
                && self.ui.tree.parent(n) == self.parent
                && self.ui.tree.kind(n) == Some(kind)
        });
        let node = match existing {
            Some(n) => n,
            None => match self.spawn(kind, key) {
                Some(n) => n,
                // Out of nodes or memory: hand out the parent (or a dead id) so the caller's
                // code keeps running; the failure is in the report through the tree's limits.
                None => return self.parent.unwrap_or(NodeId::from_parts(u32::MAX, 0)),
            },
        };
        // Order: right after the previous call's node.
        let expected = match self.prev {
            Some(p) => self.ui.tree.next_sibling(p),
            None => match self.parent {
                Some(p) => self.ui.tree.first_child(p),
                None => self.ui.tree.roots().next(),
            },
        };
        if expected != Some(node) {
            let _ = self.ui.tree.move_node(node, self.parent, expected);
        }
        self.prev = Some(node);
        let frame = self.ui.im.frame;
        if let Some(d) = self.ui.nodes.get_mut(node) {
            d.im_seen = frame;
        }
        node
    }

    fn spawn(&mut self, kind: NodeKind, key: ImKey) -> Option<NodeId> {
        let node = self.ui.tree.spawn(self.parent, NodeDesc::new(kind)).ok()?;
        self.ui.im.map.try_reserve(1).ok()?;
        self.ui.im.map.insert(key, node);
        let d = self.ui.nodes.ensure(node)?;
        d.flags = d.flags.with(NodeFlags::IMMEDIATE, true);
        d.im_key = Some(key);
        Some(node)
    }

    /// Runs `f` in a scope whose calls build the children of `node`; children not called are
    /// despawned when it ends.
    pub fn children<R>(&mut self, node: NodeId, f: impl FnOnce(&mut Im<'_>) -> R) -> R {
        let base = self.ui.im.sites.len();
        let mut inner = Im {
            ui: &mut *self.ui,
            parent: Some(node),
            prev: None,
            sites_base: base,
            next_key: None,
        };
        let r = f(&mut inner);
        inner.end_scope();
        r
    }

    fn end_scope(self) {
        let frame = self.ui.im.frame;
        let mut doomed = core::mem::take(&mut self.ui.im.doomed);
        doomed.clear();
        let mut n = match self.prev {
            Some(p) => self.ui.tree.next_sibling(p),
            None => match self.parent {
                Some(p) => self.ui.tree.first_child(p),
                None => self.ui.tree.roots().next(),
            },
        };
        while let Some(c) = n {
            if self
                .ui
                .nodes
                .get(c)
                .is_some_and(|d| d.flags.contains(NodeFlags::IMMEDIATE) && d.im_seen != frame)
            {
                doomed.push(c);
            }
            n = self.ui.tree.next_sibling(c);
        }
        for &c in &doomed {
            let _ = self.ui.despawn(c);
        }
        doomed.clear();
        self.ui.im.doomed = doomed;
        self.ui.im.sites.truncate(self.sites_base);
    }

    /// Sets a node's style rules (nothing happens when they are the same as before).
    pub fn style(&mut self, node: NodeId, rules: &Arc<StyleRules>) {
        let _ = self.ui.set_style(node, Arc::clone(rules));
    }

    /// Assigns a PSS name selector (`#name`) to a node.
    pub fn style_name(&mut self, node: NodeId, name: Option<&str>) {
        let _ = self.ui.set_style_name(node, name);
    }

    /// Assigns a PSS element type selector to a node.
    pub fn style_type(&mut self, node: NodeId, kind: Option<&str>) {
        let _ = self.ui.set_style_type(node, kind);
    }

    /// Adds a PSS class selector to a node.
    pub fn style_class(&mut self, node: NodeId, class: &str) {
        let _ = self.ui.add_style_class(node, class);
    }

    /// Removes a PSS class selector from a node.
    pub fn remove_style_class(&mut self, node: NodeId, class: &str) {
        let _ = self.ui.remove_style_class(node, class);
    }

    /// Sets a node's text (nothing happens when it is the same as before).
    pub fn text(&mut self, node: NodeId, text: &str) {
        let unchanged = self.ui.text(node) == Some(text);
        if !unchanged {
            let _ = self.ui.set_text(node, text.to_owned());
        }
    }

    /// Sets or clears state flags.
    pub fn state(&mut self, node: NodeId, flags: StateFlags, on: bool) {
        let _ = self.ui.set_state(node, flags, on);
    }

    /// Makes a node focusable.
    pub fn focusable(&mut self, node: NodeId) {
        let _ = self.ui.set_focusable(node, true);
    }

    /// Attaches a behavior made by `make` unless the node already has one of type `B`.
    #[track_caller]
    pub fn attach_once<B: Behavior>(&mut self, node: NodeId, make: impl FnOnce() -> B) {
        if self.ui.behavior::<B>(node).is_none() {
            let _ = self.ui.attach(node, make());
        }
    }

    /// A node's behavior of type `B`.
    #[must_use]
    pub fn behavior<B: Behavior>(&self, node: NodeId) -> Option<&B> {
        self.ui.behavior::<B>(node)
    }

    /// A node's behavior of type `B`, mutably.
    pub fn behavior_mut<B: Behavior>(&mut self, node: NodeId) -> Option<&mut B> {
        self.ui.behavior_mut::<B>(node)
    }

    /// The stored value of type `T`, inserted with `make` when missing (`None` only when
    /// memory for it could not be found).
    pub fn resource_or_insert_with<T: Any + Send>(
        &mut self,
        make: impl FnOnce() -> T,
    ) -> Option<&mut T> {
        if self.ui.resource::<T>().is_none() {
            self.ui.insert_resource(make());
        }
        self.ui.resource_mut::<T>()
    }

    /// The frame number.
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.ui.frame_number()
    }

    /// The frame's time in seconds.
    #[must_use]
    pub fn time(&self) -> f64 {
        self.ui.time()
    }
}
