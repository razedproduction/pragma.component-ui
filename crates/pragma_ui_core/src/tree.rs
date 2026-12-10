//! The retained node tree (`docs/architecture.md` §4, DECISIONS.md #15, #37, #39).
//!
//! Nodes are rows of SoA tables addressed by [`NodeId`]s from the tree's own
//! [`IdAllocator`]. A node has a [`NodeKind`], an optional [`NodeKey`] unique among its siblings,
//! parent and sibling links, and [`DirtyFlags`] per frame stage. The tree has several roots,
//! ordered as they were created (or moved).
//!
//! **Traversals are iterative**: they follow the links, so a deep tree costs no stack. **Limits**
//! on node count and depth come from [`UiLimits`]. **Dirty tracking** keeps a queue of slots with
//! any dirty bit, so a stage visits only dirty nodes and an idle frame visits nothing; the queue
//! never allocates while marking, because its capacity grows with the slot count.
//!
//! **Transactions** (DECISIONS.md #39): between [`NodeTree::begin`] and [`NodeTree::commit`],
//! every change is journaled; [`NodeTree::rollback`] restores the tree exactly — structure,
//! keys, dirty bits. Despawned subtrees are only detached inside a transaction and freed at the
//! commit, so a rollback can reattach them.

use core::fmt;
use core::ops::{BitAnd, BitOr, BitOrAssign, Not};

use crate::UiError;
use crate::id::{IdAllocator, NodeId, UiId};
use crate::key::{KeyPath, NodeKey};
use crate::limits::UiLimits;

/// The kind of a node. Widgets are not kinds: a button is an `Element` with behaviors attached
/// (DECISIONS.md #15).
///
/// ```
/// use pragma_ui_core::tree::NodeKind;
///
/// assert_eq!(NodeKind::default(), NodeKind::Element);
/// assert_eq!(NodeKind::Text.name(), "text");
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NodeKind {
    /// A box: the container of everything else.
    #[default]
    Element,
    /// A run of text (content and shaping from roadmap M3).
    Text,
    /// An image (roadmap M2).
    Image,
    /// An external texture such as a 3D view or a minimap (roadmap M6).
    Viewport,
    /// A node that paints and measures itself through `CustomPaint` and `CustomLayout`.
    Custom,
}

impl NodeKind {
    /// The kind's name in tree dumps and selectors.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Element => "element",
            Self::Text => "text",
            Self::Image => "image",
            Self::Viewport => "viewport",
            Self::Custom => "custom",
        }
    }
}

/// What a new node is: its kind and key. Grows with classes, a name and inline styles in later
/// milestones, so it is built with methods (DECISIONS.md #55).
///
/// ```
/// use pragma_ui_core::tree::{NodeDesc, NodeKind};
/// use pragma_ui_core::key::NodeKey;
///
/// let desc = NodeDesc::element().with_key("play");
/// assert_eq!(desc.kind, NodeKind::Element);
/// assert_eq!(desc.key, Some(NodeKey::name("play")));
/// assert_eq!(NodeDesc::new(NodeKind::Text).key, None);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct NodeDesc {
    /// The node kind.
    pub kind: NodeKind,
    /// The key among siblings.
    pub key: Option<NodeKey>,
}

impl NodeDesc {
    /// A node of `kind` without a key.
    #[must_use]
    pub const fn new(kind: NodeKind) -> Self {
        Self { kind, key: None }
    }

    /// An `Element` without a key.
    #[must_use]
    pub const fn element() -> Self {
        Self::new(NodeKind::Element)
    }

    /// The description with a key.
    #[must_use]
    pub fn with_key(mut self, key: impl Into<NodeKey>) -> Self {
        self.key = Some(key.into());
        self
    }
}

/// Which frame stages a node needs (DECISIONS.md #14): a bit set.
///
/// ```
/// use pragma_ui_core::tree::DirtyFlags;
///
/// let f = DirtyFlags::LAYOUT | DirtyFlags::PAINT;
/// assert!(f.contains(DirtyFlags::PAINT) && !f.contains(DirtyFlags::STYLE));
/// assert!(DirtyFlags::ALL.contains(f));
/// assert!((f & !DirtyFlags::LAYOUT) == DirtyFlags::PAINT);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DirtyFlags(u8);

impl DirtyFlags {
    /// Nothing to do.
    pub const NONE: Self = Self(0);
    /// The computed style must be recomputed (stage 4).
    pub const STYLE: Self = Self(1);
    /// The layout must be recomputed (stage 5).
    pub const LAYOUT: Self = Self(1 << 1);
    /// Animations on the node must advance (stage 6).
    pub const ANIMATE: Self = Self(1 << 2);
    /// The node must be repainted (stage 7).
    pub const PAINT: Self = Self(1 << 3);
    /// Every stage.
    pub const ALL: Self = Self(0b1111);

    /// The raw bits.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether no bit is set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether every bit of `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any bit of `other` is set.
    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl BitOr for DirtyFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for DirtyFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for DirtyFlags {
    type Output = Self;
    fn bitand(self, rhs: Self) -> Self {
        Self(self.0 & rhs.0)
    }
}

impl Not for DirtyFlags {
    type Output = Self;
    fn not(self) -> Self {
        Self(!self.0 & Self::ALL.0)
    }
}

impl fmt::Debug for DirtyFlags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = [
            (Self::STYLE, "STYLE"),
            (Self::LAYOUT, "LAYOUT"),
            (Self::ANIMATE, "ANIMATE"),
            (Self::PAINT, "PAINT"),
        ];
        f.write_str("DirtyFlags(")?;
        let mut first = true;
        for (flag, name) in names {
            if self.contains(flag) {
                if !first {
                    f.write_str(" | ")?;
                }
                f.write_str(name)?;
                first = false;
            }
        }
        f.write_str(")")
    }
}

/// "No slot" in the link tables.
const NONE: u32 = u32::MAX;

/// The state of a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// No node: a free slot, or a reserved id not inserted yet.
    Vacant,
    /// A node in the tree.
    Present,
    /// A node despawned inside the open transaction, freed at the commit.
    Removing,
}

#[derive(Debug, Clone, Copy)]
struct Links {
    linked: bool,
    parent: u32,
    first_child: u32,
    last_child: u32,
    prev: u32,
    next: u32,
    children: u32,
    depth: u32,
}

impl Links {
    const EMPTY: Self = Self {
        linked: false,
        parent: NONE,
        first_child: NONE,
        last_child: NONE,
        prev: NONE,
        next: NONE,
        children: 0,
        depth: 0,
    };
}

/// A journal entry: how to undo one change.
#[derive(Debug, Clone, Copy)]
enum Undo {
    /// An id was reserved inside the transaction: free it.
    Reserved(NodeId),
    /// A reserved id was inserted: unlink it and make it reserved again.
    Inserted(NodeId),
    /// A node was unlinked from `parent` before `next`: link it back there.
    Unlinked { node: u32, parent: u32, next: u32 },
    /// A node was linked somewhere by a move: unlink it (an `Unlinked` entry before it restores
    /// the old place).
    Linked { node: u32 },
    /// A subtree was hidden by a despawn: show it again.
    Hidden { node: u32 },
    /// A key changed.
    Key { node: u32, old: Option<NodeKey> },
    /// Dirty bits changed.
    Dirty { node: u32, old: DirtyFlags },
}

/// The retained tree of a UI: SoA tables, links, keys, dirty bits and transactions.
///
/// ```
/// use pragma_ui_core::tree::{NodeDesc, NodeTree};
/// use pragma_ui_core::limits::UiLimits;
///
/// let mut tree = NodeTree::new(UiLimits::default());
/// let menu = tree.spawn(None, NodeDesc::element().with_key("menu"))?;
/// let play = tree.spawn(Some(menu), NodeDesc::element().with_key("play"))?;
/// let quit = tree.spawn(Some(menu), NodeDesc::element().with_key("quit"))?;
/// assert_eq!(tree.find("menu/quit"), Some(quit));
/// assert_eq!(tree.children(menu).collect::<Vec<_>>(), [play, quit]);
/// assert_eq!(tree.key_path(quit).map(|p| p.to_string()).as_deref(), Some("menu/quit"));
///
/// // A transaction is all or nothing.
/// tree.begin()?;
/// tree.despawn(play)?;
/// tree.spawn(Some(menu), NodeDesc::element().with_key("options"))?;
/// tree.rollback();
/// assert!(tree.contains(play));
/// assert_eq!(tree.find("menu/options"), None);
///
/// tree.despawn(menu)?;
/// assert!(tree.is_empty());
/// assert_eq!(tree.drain_removed().count(), 3);
/// # Ok::<(), pragma_ui_core::UiError>(())
/// ```
pub struct NodeTree {
    ids: IdAllocator<NodeId>,
    limits: UiLimits,
    // SoA tables, indexed by slot.
    state: Vec<State>,
    kind: Vec<NodeKind>,
    key: Vec<Option<NodeKey>>,
    links: Vec<Links>,
    dirty: Vec<DirtyFlags>,
    queued: Vec<bool>,
    // The root list.
    first_root: u32,
    last_root: u32,
    root_count: u32,
    present_count: usize,
    // Slots with dirty bits; capacity ≥ slot count, so a push never allocates.
    dirty_queue: Vec<u32>,
    // Freed nodes, for the owner to drop what it keeps per node.
    removed: Vec<NodeId>,
    // Transaction state.
    in_tx: bool,
    journal: Vec<Undo>,
    pending: Vec<u32>,
    tx_queue_len: usize,
    // Scratch for traversals that collect (reused, so steady state never allocates).
    scratch: Vec<u32>,
}

impl fmt::Debug for NodeTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeTree")
            .field("nodes", &self.present_count)
            .field("roots", &self.root_count)
            .field("slots", &self.ids.slot_count())
            .field("in_transaction", &self.in_tx)
            .finish()
    }
}

#[inline]
fn ix(i: u32) -> usize {
    i as usize
}

impl NodeTree {
    /// An empty tree with the given limits.
    #[must_use]
    pub fn new(limits: UiLimits) -> Self {
        Self {
            ids: IdAllocator::new(),
            limits,
            state: Vec::new(),
            kind: Vec::new(),
            key: Vec::new(),
            links: Vec::new(),
            dirty: Vec::new(),
            queued: Vec::new(),
            first_root: NONE,
            last_root: NONE,
            root_count: 0,
            present_count: 0,
            dirty_queue: Vec::new(),
            removed: Vec::new(),
            in_tx: false,
            journal: Vec::new(),
            pending: Vec::new(),
            tx_queue_len: 0,
            scratch: Vec::new(),
        }
    }

    /// The limits.
    #[must_use]
    pub fn limits(&self) -> UiLimits {
        self.limits
    }

    /// Changes the limits. Existing nodes stay even if they exceed the new limits; only new
    /// operations are checked.
    pub fn set_limits(&mut self, limits: UiLimits) {
        self.limits = limits;
    }

    // ---------------------------------------------------------------------------------------
    // Queries.

    /// The number of nodes in the tree (not counting reserved ids).
    #[must_use]
    pub fn len(&self) -> usize {
        self.present_count
    }

    /// Whether the tree has no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.present_count == 0
    }

    /// Whether `id` names a node in the tree.
    #[must_use]
    pub fn contains(&self, id: NodeId) -> bool {
        self.ids.is_live(id) && self.state_of(id.index()) == State::Present
    }

    fn state_of(&self, slot: u32) -> State {
        self.state.get(ix(slot)).copied().unwrap_or(State::Vacant)
    }

    /// Whether `id` was reserved by [`reserve`](Self::reserve) and not inserted yet.
    #[must_use]
    pub fn is_reserved(&self, id: NodeId) -> bool {
        self.ids.is_live(id) && self.state_of(id.index()) == State::Vacant
    }

    fn slot(&self, id: NodeId) -> Option<usize> {
        self.contains(id).then_some(ix(id.index()))
    }

    fn slot_or_stale(&self, id: NodeId) -> Result<u32, UiError> {
        if self.contains(id) {
            Ok(id.index())
        } else {
            Err(UiError::stale(id))
        }
    }

    fn id_at(&self, slot: u32) -> Option<NodeId> {
        if slot == NONE {
            return None;
        }
        self.ids.live_at(slot)
    }

    fn link(&self, slot: u32) -> Links {
        self.links.get(ix(slot)).copied().unwrap_or(Links::EMPTY)
    }

    fn link_mut(&mut self, slot: u32) -> Option<&mut Links> {
        self.links.get_mut(ix(slot))
    }

    /// The kind of a node.
    #[must_use]
    pub fn kind(&self, id: NodeId) -> Option<NodeKind> {
        self.slot(id).and_then(|s| self.kind.get(s).copied())
    }

    /// The key of a node, if it has one.
    #[must_use]
    pub fn key(&self, id: NodeId) -> Option<NodeKey> {
        self.slot(id)
            .and_then(|s| self.key.get(s).copied().flatten())
    }

    /// The parent of a node; `None` for roots and stale ids.
    #[must_use]
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .and_then(|l| self.id_at(l.parent))
    }

    /// The first child of a node.
    #[must_use]
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .and_then(|l| self.id_at(l.first_child))
    }

    /// The last child of a node.
    #[must_use]
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .and_then(|l| self.id_at(l.last_child))
    }

    /// The next sibling (the next root, for a root).
    #[must_use]
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .and_then(|l| self.id_at(l.next))
    }

    /// The previous sibling (the previous root, for a root).
    #[must_use]
    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .and_then(|l| self.id_at(l.prev))
    }

    /// The number of children.
    #[must_use]
    pub fn child_count(&self, id: NodeId) -> usize {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .map_or(0, |l| ix(l.children))
    }

    /// The depth of a node: 0 for a root.
    #[must_use]
    pub fn depth(&self, id: NodeId) -> Option<u32> {
        self.slot(id)
            .and_then(|s| self.links.get(s))
            .map(|l| l.depth)
    }

    /// The dirty bits of a node.
    #[must_use]
    pub fn dirty(&self, id: NodeId) -> DirtyFlags {
        self.slot(id)
            .and_then(|s| self.dirty.get(s).copied())
            .unwrap_or_default()
    }

    /// The number of roots.
    #[must_use]
    pub fn root_count(&self) -> usize {
        ix(self.root_count)
    }

    /// The roots, in order (later roots are drawn above earlier ones).
    pub fn roots(&self) -> Siblings<'_> {
        Siblings {
            tree: self,
            next: self.first_root,
        }
    }

    /// The children of a node, in order. Empty for a stale id.
    pub fn children(&self, id: NodeId) -> Siblings<'_> {
        let next = self
            .slot(id)
            .and_then(|s| self.links.get(s))
            .map_or(NONE, |l| l.first_child);
        Siblings { tree: self, next }
    }

    /// The subtree of a node in pre-order, the node first. Iterative: no recursion, no
    /// allocation. Empty for a stale id.
    pub fn subtree(&self, id: NodeId) -> Subtree<'_> {
        let root = if self.contains(id) { id.index() } else { NONE };
        Subtree {
            tree: self,
            root,
            next: root,
        }
    }

    /// All nodes in index order.
    pub fn iter(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.ids
            .iter()
            .filter(|id| self.state_of(id.index()) == State::Present)
    }

    /// The child of `parent` (or the root, for `None`) with the key `key`.
    #[must_use]
    pub fn child_by_key(&self, parent: Option<NodeId>, key: NodeKey) -> Option<NodeId> {
        let first = match parent {
            Some(p) => self.links.get(self.slot(p)?)?.first_child,
            None => self.first_root,
        };
        self.find_sibling(first, |k| k == key)
    }

    fn find_sibling(
        &self,
        mut slot: u32,
        mut matches: impl FnMut(NodeKey) -> bool,
    ) -> Option<NodeId> {
        while slot != NONE {
            if self
                .key
                .get(ix(slot))
                .copied()
                .flatten()
                .is_some_and(&mut matches)
            {
                return self.id_at(slot);
            }
            slot = self.link(slot).next;
        }
        None
    }

    /// The node at a key path in its text form (`menu/buttons/play`, `list/#3`), starting from
    /// the roots. Does not allocate.
    #[must_use]
    pub fn find(&self, path: &str) -> Option<NodeId> {
        if path.is_empty() {
            return None;
        }
        let mut first = self.first_root;
        let mut found = None;
        for segment in path.split('/') {
            let id = self.find_sibling(first, |k| k.matches(segment))?;
            first = self.link(id.index()).first_child;
            found = Some(id);
        }
        found
    }

    /// The node at a key path, starting from the roots.
    #[must_use]
    pub fn find_path(&self, path: &KeyPath) -> Option<NodeId> {
        let mut first = self.first_root;
        let mut found = None;
        for &key in path.keys() {
            let id = self.find_sibling(first, |k| k == key)?;
            first = self.link(id.index()).first_child;
            found = Some(id);
        }
        found
    }

    /// The key path of a node, or `None` if the node or one of its ancestors has no key.
    #[must_use]
    pub fn key_path(&self, id: NodeId) -> Option<KeyPath> {
        let mut slot = self.slot_or_stale(id).ok()?;
        let mut keys = Vec::new();
        while slot != NONE {
            keys.push(self.key.get(ix(slot)).copied().flatten()?);
            slot = self.link(slot).parent;
        }
        keys.reverse();
        Some(KeyPath::from_keys(keys))
    }

    /// A readable name of a node for messages: its key path, or its id with the nearest keyed
    /// ancestor's path (`menu/<NodeId(4v0)>`).
    #[must_use]
    pub fn describe(&self, id: NodeId) -> String {
        if let Some(path) = self.key_path(id) {
            return path.to_string();
        }
        let mut ancestor = self.parent(id);
        while let Some(a) = ancestor {
            if let Some(path) = self.key_path(a) {
                return format!("{path}/…/<{id}>");
            }
            ancestor = self.parent(a);
        }
        format!("<{id}>")
    }

    /// Whether `ancestor` is `id` or one of its ancestors.
    #[must_use]
    pub fn is_ancestor_or_self(&self, ancestor: NodeId, id: NodeId) -> bool {
        if !self.contains(ancestor) || !self.contains(id) {
            return false;
        }
        let mut slot = id.index();
        while slot != NONE {
            if slot == ancestor.index() {
                return true;
            }
            slot = self.link(slot).parent;
        }
        false
    }

    // ---------------------------------------------------------------------------------------
    // Mutation.

    /// Reserves an id for a node to be inserted later. Counts against
    /// [`UiLimits::max_nodes`]. Inside a transaction, a rollback frees it.
    ///
    /// # Errors
    ///
    /// [`UiError::TooManyNodes`] at the limit, [`UiError::OutOfMemory`] if the tables cannot
    /// grow.
    pub fn reserve(&mut self) -> Result<NodeId, UiError> {
        let live = u32::try_from(self.ids.len()).unwrap_or(u32::MAX);
        if live >= self.limits.max_nodes {
            return Err(UiError::TooManyNodes {
                limit: self.limits.max_nodes,
            });
        }
        self.grow_tables()?;
        let id = self.ids.allocate()?;
        self.reset_slot(id.index());
        if self.in_tx {
            self.journal_push(Undo::Reserved(id))?;
        }
        Ok(id)
    }

    /// Frees an id from [`reserve`](Self::reserve) that was never inserted.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] if `id` is not a reserved id.
    pub fn unreserve(&mut self, id: NodeId) -> Result<(), UiError> {
        if !self.is_reserved(id) {
            return Err(UiError::stale(id));
        }
        self.ids.free(id)
    }

    /// Makes sure every table has room for one more slot, so creating it cannot fail halfway.
    fn grow_tables(&mut self) -> Result<(), UiError> {
        let oom = |_| UiError::OutOfMemory {
            what: "the node tree",
        };
        let slots = self.ids.slot_count();
        // A new slot is created only when the free list is empty; reserving one extra slot of
        // room in each table is enough either way.
        let need = |len: usize| usize::from(len <= slots);
        self.state
            .try_reserve(need(self.state.len()))
            .map_err(oom)?;
        self.kind.try_reserve(need(self.kind.len())).map_err(oom)?;
        self.key.try_reserve(need(self.key.len())).map_err(oom)?;
        self.links
            .try_reserve(need(self.links.len()))
            .map_err(oom)?;
        self.dirty
            .try_reserve(need(self.dirty.len()))
            .map_err(oom)?;
        self.queued
            .try_reserve(need(self.queued.len()))
            .map_err(oom)?;
        // The dirty queue holds each slot at most once.
        let queue_room = slots
            .saturating_add(1)
            .saturating_sub(self.dirty_queue.len());
        self.dirty_queue.try_reserve(queue_room).map_err(oom)?;
        // A rollback may push every live node into `removed`; keep that infallible too.
        let removed_room = slots.saturating_add(1).saturating_sub(self.removed.len());
        self.removed.try_reserve(removed_room).map_err(oom)?;
        self.scratch
            .try_reserve(slots.saturating_add(1).saturating_sub(self.scratch.len()))
            .map_err(oom)?;
        Ok(())
    }

    fn reset_slot(&mut self, slot: u32) {
        let i = ix(slot);
        if i == self.state.len() {
            // Room was reserved by `grow_tables`.
            self.state.push(State::Vacant);
            self.kind.push(NodeKind::Element);
            self.key.push(None);
            self.links.push(Links::EMPTY);
            self.dirty.push(DirtyFlags::NONE);
            self.queued.push(false);
        } else {
            if let Some(p) = self.state.get_mut(i) {
                *p = State::Vacant;
            }
            if let Some(k) = self.key.get_mut(i) {
                *k = None;
            }
            if let Some(l) = self.links.get_mut(i) {
                *l = Links::EMPTY;
            }
        }
    }

    fn journal_push(&mut self, undo: Undo) -> Result<(), UiError> {
        self.journal
            .try_reserve(1)
            .map_err(|_| UiError::OutOfMemory {
                what: "the tree journal",
            })?;
        self.journal.push(undo);
        Ok(())
    }

    /// Spawns a node: a child of `parent` (appended after its children), or a new root (on top
    /// of the other roots) for `None`.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a stale parent, [`UiError::DuplicateKey`],
    /// [`UiError::InvalidKey`], [`UiError::TooManyNodes`], [`UiError::TooDeep`],
    /// [`UiError::OutOfMemory`]. On an error nothing changes (except, outside a transaction, the
    /// generation of an id slot that was reserved and freed again).
    pub fn spawn(&mut self, parent: Option<NodeId>, desc: NodeDesc) -> Result<NodeId, UiError> {
        self.check_insert(parent, desc)?;
        let id = self.reserve()?;
        if let Err(e) = self.insert(id, parent, desc) {
            if !self.in_tx {
                let _ = self.ids.free(id);
            }
            return Err(e);
        }
        Ok(id)
    }

    fn check_insert(&self, parent: Option<NodeId>, desc: NodeDesc) -> Result<u32, UiError> {
        let parent_slot = match parent {
            Some(p) => self.slot_or_stale(p)?,
            None => NONE,
        };
        let depth = if parent_slot == NONE {
            0
        } else {
            self.link(parent_slot).depth.saturating_add(1)
        };
        if depth >= self.limits.max_depth {
            return Err(UiError::TooDeep {
                limit: self.limits.max_depth,
            });
        }
        if let Some(key) = desc.key {
            key.validate()?;
            let first = if parent_slot == NONE {
                self.first_root
            } else {
                self.link(parent_slot).first_child
            };
            if self.find_sibling(first, |k| k == key).is_some() {
                return Err(UiError::DuplicateKey { key });
            }
        }
        Ok(parent_slot)
    }

    /// Inserts a node under an id from [`reserve`](Self::reserve).
    ///
    /// # Errors
    ///
    /// As [`spawn`](Self::spawn), and [`UiError::StaleId`] if `id` is not reserved.
    pub fn insert(
        &mut self,
        id: NodeId,
        parent: Option<NodeId>,
        desc: NodeDesc,
    ) -> Result<(), UiError> {
        if !self.is_reserved(id) {
            return Err(UiError::stale(id));
        }
        let parent_slot = self.check_insert(parent, desc)?;
        if self.in_tx {
            self.journal_push(Undo::Inserted(id))?;
        }
        let slot = id.index();
        let i = ix(slot);
        if let Some(k) = self.kind.get_mut(i) {
            *k = desc.kind;
        }
        if let Some(k) = self.key.get_mut(i) {
            *k = desc.key;
        }
        if let Some(p) = self.state.get_mut(i) {
            *p = State::Present;
        }
        self.present_count = self.present_count.saturating_add(1);
        self.link_before(slot, parent_slot, NONE);
        let depth = if parent_slot == NONE {
            0
        } else {
            self.link(parent_slot).depth.saturating_add(1)
        };
        if let Some(l) = self.link_mut(slot) {
            l.depth = depth;
        }
        self.mark_slot(slot, DirtyFlags::ALL);
        if parent_slot != NONE {
            self.mark_slot(parent_slot, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        Ok(())
    }

    /// Despawns a node and its whole subtree. Outside a transaction the ids are freed at once;
    /// inside one the subtree is detached and freed at [`commit`](Self::commit). Freed ids are
    /// reported by [`drain_removed`](Self::drain_removed).
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a stale id; [`UiError::OutOfMemory`] if the journal cannot grow.
    pub fn despawn(&mut self, id: NodeId) -> Result<(), UiError> {
        if self.in_tx && self.ids.is_live(id) && self.state_of(id.index()) == State::Removing {
            // Already despawned in this transaction (with an ancestor or by itself).
            return Ok(());
        }
        let slot = self.slot_or_stale(id)?;
        let l = self.link(slot);
        if self.in_tx {
            self.journal
                .try_reserve(2)
                .map_err(|_| UiError::OutOfMemory {
                    what: "the tree journal",
                })?;
            self.pending
                .try_reserve(1)
                .map_err(|_| UiError::OutOfMemory {
                    what: "the tree journal",
                })?;
            self.journal.push(Undo::Unlinked {
                node: slot,
                parent: l.parent,
                next: l.next,
            });
            self.journal.push(Undo::Hidden { node: slot });
        }
        if l.parent != NONE {
            self.mark_slot(l.parent, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        self.unlink(slot);
        self.set_subtree_state(slot, State::Removing);
        if self.in_tx {
            self.pending.push(slot);
        } else {
            self.free_subtree(slot);
        }
        Ok(())
    }

    /// Sets or clears the key of a node.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`], [`UiError::InvalidKey`], [`UiError::DuplicateKey`],
    /// [`UiError::OutOfMemory`].
    pub fn set_key(&mut self, id: NodeId, key: Option<NodeKey>) -> Result<(), UiError> {
        let slot = self.slot_or_stale(id)?;
        let old = self.key.get(ix(slot)).copied().flatten();
        if old == key {
            return Ok(());
        }
        if let Some(key) = key {
            key.validate()?;
            let parent = self.link(slot).parent;
            let first = if parent == NONE {
                self.first_root
            } else {
                self.link(parent).first_child
            };
            if self.find_sibling(first, |k| k == key).is_some() {
                return Err(UiError::DuplicateKey { key });
            }
        }
        if self.in_tx {
            self.journal_push(Undo::Key { node: slot, old })?;
        }
        if let Some(k) = self.key.get_mut(ix(slot)) {
            *k = key;
        }
        Ok(())
    }

    /// Moves a node (with its subtree) under `parent` (`None`: among the roots), before the
    /// sibling `before` (`None`: last). Moving a node to where it already is changes nothing.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`]; [`UiError::InvalidOperation`] if `parent` is in the node's own
    /// subtree or `before` is not a child of `parent`; [`UiError::DuplicateKey`] if the new
    /// siblings have the node's key; [`UiError::TooDeep`]; [`UiError::OutOfMemory`].
    pub fn move_node(
        &mut self,
        id: NodeId,
        parent: Option<NodeId>,
        before: Option<NodeId>,
    ) -> Result<(), UiError> {
        let slot = self.slot_or_stale(id)?;
        let parent_slot = match parent {
            Some(p) => {
                let ps = self.slot_or_stale(p)?;
                if self.is_ancestor_or_self(id, p) {
                    return Err(UiError::InvalidOperation {
                        reason: "a node cannot move into its own subtree",
                    });
                }
                ps
            }
            None => NONE,
        };
        let before_slot = match before {
            Some(b) => {
                let bs = self.slot_or_stale(b)?;
                if self.link(bs).parent != parent_slot {
                    return Err(UiError::InvalidOperation {
                        reason: "`before` is not a child of the new parent",
                    });
                }
                bs
            }
            None => NONE,
        };
        let l = self.link(slot);
        if before_slot == slot || (l.parent == parent_slot && l.next == before_slot) {
            return Ok(());
        }
        if l.parent != parent_slot {
            if let Some(key) = self.key.get(ix(slot)).copied().flatten() {
                let first = if parent_slot == NONE {
                    self.first_root
                } else {
                    self.link(parent_slot).first_child
                };
                if self.find_sibling(first, |k| k == key).is_some() {
                    return Err(UiError::DuplicateKey { key });
                }
            }
            let new_depth = if parent_slot == NONE {
                0
            } else {
                self.link(parent_slot).depth.saturating_add(1)
            };
            let below = self.subtree_height(slot);
            if new_depth.saturating_add(below) >= self.limits.max_depth {
                return Err(UiError::TooDeep {
                    limit: self.limits.max_depth,
                });
            }
        }
        if self.in_tx {
            self.journal
                .try_reserve(2)
                .map_err(|_| UiError::OutOfMemory {
                    what: "the tree journal",
                })?;
            self.journal.push(Undo::Unlinked {
                node: slot,
                parent: l.parent,
                next: l.next,
            });
            self.journal.push(Undo::Linked { node: slot });
        }
        if l.parent != NONE {
            self.mark_slot(l.parent, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        self.unlink(slot);
        self.link_before(slot, parent_slot, before_slot);
        self.update_depths(slot);
        if parent_slot != NONE {
            self.mark_slot(parent_slot, DirtyFlags::LAYOUT | DirtyFlags::PAINT);
        }
        self.mark_slot(
            slot,
            DirtyFlags::STYLE | DirtyFlags::LAYOUT | DirtyFlags::PAINT,
        );
        Ok(())
    }

    /// Marks a node dirty for the given stages. Never allocates.
    ///
    /// # Errors
    ///
    /// [`UiError::StaleId`] for a stale id.
    pub fn mark_dirty(&mut self, id: NodeId, flags: DirtyFlags) -> Result<(), UiError> {
        let slot = self.slot_or_stale(id)?;
        self.mark_slot(slot, flags);
        Ok(())
    }

    fn mark_slot(&mut self, slot: u32, flags: DirtyFlags) {
        let i = ix(slot);
        let Some(old) = self.dirty.get(i).copied() else {
            return;
        };
        let new = old | flags;
        if new == old {
            return;
        }
        if self.in_tx {
            // A failed journal push leaves the node dirtier than before on a rollback, which
            // costs only work, never correctness.
            if self.journal.try_reserve(1).is_ok() {
                self.journal.push(Undo::Dirty { node: slot, old });
            }
        }
        if let Some(d) = self.dirty.get_mut(i) {
            *d = new;
        }
        if let Some(q) = self.queued.get_mut(i)
            && !*q
        {
            *q = true;
            // Capacity ≥ slot count (`grow_tables`), so this push never allocates.
            self.dirty_queue.push(slot);
        }
    }

    // ---------------------------------------------------------------------------------------
    // Dirty-only visits.

    /// Whether any node is dirty.
    #[must_use]
    pub fn has_dirty(&self) -> bool {
        !self.dirty_queue.is_empty()
    }

    /// Calls `f` for every node with any bit of `stage`, in the order the nodes became dirty,
    /// and clears those bits. Returns how many nodes were visited. Visits only dirty nodes and
    /// never allocates.
    pub fn visit_dirty(&mut self, stage: DirtyFlags, mut f: impl FnMut(NodeId)) -> usize {
        let mut visited = 0_usize;
        for k in 0..self.dirty_queue.len() {
            let Some(slot) = self.dirty_queue.get(k).copied() else {
                break;
            };
            let i = ix(slot);
            let flags = self.dirty.get(i).copied().unwrap_or_default();
            if !flags.intersects(stage) {
                continue;
            }
            if let Some(d) = self.dirty.get_mut(i) {
                *d = flags & !stage;
            }
            if self.state_of(slot) == State::Present
                && let Some(id) = self.ids.live_at(slot)
            {
                visited = visited.saturating_add(1);
                f(id);
            }
        }
        visited
    }

    /// Drops clean and stale slots from the dirty queue; call at the end of a frame.
    pub fn compact_dirty(&mut self) {
        let dirty = &self.dirty;
        let state = &self.state;
        let queued = &mut self.queued;
        self.dirty_queue.retain(|&slot| {
            let keep = state.get(ix(slot)) == Some(&State::Present)
                && dirty.get(ix(slot)).is_some_and(|d| !d.is_empty());
            if !keep && let Some(q) = queued.get_mut(ix(slot)) {
                *q = false;
            }
            keep
        });
    }

    // ---------------------------------------------------------------------------------------
    // Transactions.

    /// Whether a transaction is open.
    #[must_use]
    pub fn in_transaction(&self) -> bool {
        self.in_tx
    }

    /// Opens a transaction.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidOperation`] if one is already open.
    pub fn begin(&mut self) -> Result<(), UiError> {
        if self.in_tx {
            return Err(UiError::InvalidOperation {
                reason: "a transaction is already open",
            });
        }
        self.in_tx = true;
        self.journal.clear();
        self.pending.clear();
        self.tx_queue_len = self.dirty_queue.len();
        Ok(())
    }

    /// Commits the open transaction: subtrees despawned inside it are freed now (see
    /// [`drain_removed`](Self::drain_removed)). Does nothing without a transaction.
    pub fn commit(&mut self) {
        if !self.in_tx {
            return;
        }
        self.in_tx = false;
        self.journal.clear();
        let pending = core::mem::take(&mut self.pending);
        for &slot in &pending {
            self.free_subtree(slot);
        }
        self.pending = pending;
        self.pending.clear();
    }

    /// Undoes every change of the open transaction, in reverse order. Does nothing without a
    /// transaction. Never fails and never allocates.
    pub fn rollback(&mut self) {
        if !self.in_tx {
            return;
        }
        self.in_tx = false;
        while let Some(undo) = self.journal.pop() {
            match undo {
                Undo::Reserved(id) => {
                    let _ = self.ids.free(id);
                }
                Undo::Inserted(id) => {
                    let slot = id.index();
                    self.unlink(slot);
                    if let Some(p) = self.state.get_mut(ix(slot)) {
                        *p = State::Vacant;
                    }
                    self.present_count = self.present_count.saturating_sub(1);
                    if let Some(k) = self.key.get_mut(ix(slot)) {
                        *k = None;
                    }
                }
                Undo::Unlinked { node, parent, next } => {
                    self.link_before(node, parent, next);
                    self.update_depths(node);
                }
                Undo::Linked { node } => self.unlink(node),
                Undo::Hidden { node } => self.set_subtree_state(node, State::Present),
                Undo::Key { node, old } => {
                    if let Some(k) = self.key.get_mut(ix(node)) {
                        *k = old;
                    }
                }
                Undo::Dirty { node, old } => {
                    if let Some(d) = self.dirty.get_mut(ix(node)) {
                        *d = old;
                    }
                }
            }
        }
        // Slots queued inside the transaction are dequeued again.
        while self.dirty_queue.len() > self.tx_queue_len {
            if let Some(slot) = self.dirty_queue.pop()
                && let Some(q) = self.queued.get_mut(ix(slot))
            {
                *q = false;
            }
        }
        self.pending.clear();
    }

    /// Ids freed since the last call: despawned nodes and their subtrees, in the order they
    /// were freed. The owner drops what it keeps per node (behaviors, caches).
    pub fn drain_removed(&mut self) -> impl Iterator<Item = NodeId> + '_ {
        self.removed.drain(..)
    }

    // ---------------------------------------------------------------------------------------
    // Internals.

    fn unlink(&mut self, slot: u32) {
        let l = self.link(slot);
        if !l.linked {
            return;
        }
        if l.prev != NONE {
            if let Some(p) = self.link_mut(l.prev) {
                p.next = l.next;
            }
        } else if l.parent != NONE {
            if let Some(p) = self.link_mut(l.parent) {
                p.first_child = l.next;
            }
        } else {
            self.first_root = l.next;
        }
        if l.next != NONE {
            if let Some(n) = self.link_mut(l.next) {
                n.prev = l.prev;
            }
        } else if l.parent != NONE {
            if let Some(p) = self.link_mut(l.parent) {
                p.last_child = l.prev;
            }
        } else {
            self.last_root = l.prev;
        }
        if l.parent != NONE {
            if let Some(p) = self.link_mut(l.parent) {
                p.children = p.children.saturating_sub(1);
            }
        } else {
            self.root_count = self.root_count.saturating_sub(1);
        }
        if let Some(m) = self.link_mut(slot) {
            m.linked = false;
            m.parent = NONE;
            m.prev = NONE;
            m.next = NONE;
        }
    }

    /// Links a detached slot under `parent` (`NONE`: the root list) before `before` (`NONE`:
    /// last).
    fn link_before(&mut self, slot: u32, parent: u32, before: u32) {
        let prev = if before == NONE {
            if parent == NONE {
                self.last_root
            } else {
                self.link(parent).last_child
            }
        } else {
            self.link(before).prev
        };
        if let Some(m) = self.link_mut(slot) {
            m.linked = true;
            m.parent = parent;
            m.prev = prev;
            m.next = before;
        }
        if prev != NONE {
            if let Some(p) = self.link_mut(prev) {
                p.next = slot;
            }
        } else if parent == NONE {
            self.first_root = slot;
        } else if let Some(p) = self.link_mut(parent) {
            p.first_child = slot;
        }
        if before != NONE {
            if let Some(b) = self.link_mut(before) {
                b.prev = slot;
            }
        } else if parent == NONE {
            self.last_root = slot;
        } else if let Some(p) = self.link_mut(parent) {
            p.last_child = slot;
        }
        if parent == NONE {
            self.root_count = self.root_count.saturating_add(1);
        } else if let Some(p) = self.link_mut(parent) {
            p.children = p.children.saturating_add(1);
        }
    }

    /// The next slot of a pre-order walk of the subtree of `root`.
    fn next_in_subtree(&self, root: u32, slot: u32) -> u32 {
        let l = self.link(slot);
        if l.first_child != NONE {
            return l.first_child;
        }
        let mut cur = slot;
        while cur != root && cur != NONE {
            let c = self.link(cur);
            if c.next != NONE {
                return c.next;
            }
            cur = c.parent;
        }
        NONE
    }

    fn set_subtree_state(&mut self, root: u32, state: State) {
        let mut slot = root;
        while slot != NONE {
            if let Some(p) = self.state.get_mut(ix(slot))
                && *p != state
            {
                if state == State::Present {
                    self.present_count = self.present_count.saturating_add(1);
                } else if *p == State::Present {
                    self.present_count = self.present_count.saturating_sub(1);
                }
                *p = state;
            }
            slot = self.next_in_subtree(root, slot);
        }
    }

    /// Frees the ids of a detached subtree, in pre-order, and clears their slots.
    fn free_subtree(&mut self, root: u32) {
        // Collect first: freeing clears the links the walk follows.
        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        let mut slot = root;
        while slot != NONE {
            // Capacity ≥ slot count (`grow_tables`): no allocation.
            scratch.push(slot);
            slot = self.next_in_subtree(root, slot);
        }
        for &slot in &scratch {
            if let Some(id) = self.ids.live_at(slot) {
                let _ = self.ids.free(id);
                // Capacity ≥ slot count (`grow_tables`): no allocation.
                self.removed.push(id);
            }
            if let Some(d) = self.dirty.get_mut(ix(slot)) {
                *d = DirtyFlags::NONE;
            }
            if let Some(st) = self.state.get_mut(ix(slot)) {
                *st = State::Vacant;
            }
            if let Some(k) = self.key.get_mut(ix(slot)) {
                *k = None;
            }
            if let Some(l) = self.link_mut(slot) {
                *l = Links::EMPTY;
            }
        }
        scratch.clear();
        self.scratch = scratch;
    }

    /// The number of levels below `root` in its subtree (0 for a leaf).
    fn subtree_height(&self, root: u32) -> u32 {
        let base = self.link(root).depth;
        let mut max = base;
        let mut slot = root;
        while slot != NONE {
            max = max.max(self.link(slot).depth);
            slot = self.next_in_subtree(root, slot);
        }
        max.saturating_sub(base)
    }

    /// Recomputes depths in the subtree of `root` from its parent.
    fn update_depths(&mut self, root: u32) {
        let mut slot = root;
        while slot != NONE {
            let parent = self.link(slot).parent;
            let depth = if parent == NONE {
                0
            } else {
                self.link(parent).depth.saturating_add(1)
            };
            if let Some(l) = self.link_mut(slot) {
                l.depth = depth;
            }
            slot = self.next_in_subtree(root, slot);
        }
    }
}

/// An iterator over siblings (children of a node, or the roots).
#[derive(Debug, Clone)]
pub struct Siblings<'a> {
    tree: &'a NodeTree,
    next: u32,
}

impl Iterator for Siblings<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let slot = self.next;
        if slot == NONE {
            return None;
        }
        self.next = self.tree.link(slot).next;
        self.tree.id_at(slot)
    }
}

/// An iterator over a subtree in pre-order.
#[derive(Debug, Clone)]
pub struct Subtree<'a> {
    tree: &'a NodeTree,
    root: u32,
    next: u32,
}

impl Iterator for Subtree<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let slot = self.next;
        if slot == NONE {
            return None;
        }
        self.next = self.tree.next_in_subtree(self.root, slot);
        self.tree.id_at(slot)
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;

    use super::*;

    /// A naive tree: a parent map and ordered child lists, no links, no journal.
    #[derive(Clone, Default, Debug)]
    struct Model {
        parent: BTreeMap<NodeId, Option<NodeId>>,
        key: BTreeMap<NodeId, Option<NodeKey>>,
        children: BTreeMap<Option<NodeId>, Vec<NodeId>>,
    }

    impl Model {
        fn siblings(&self, p: Option<NodeId>) -> &[NodeId] {
            self.children.get(&p).map_or(&[], Vec::as_slice)
        }
        fn key_free(
            &self,
            p: Option<NodeId>,
            key: Option<NodeKey>,
            except: Option<NodeId>,
        ) -> bool {
            key.is_none_or(|k| {
                self.siblings(p)
                    .iter()
                    .all(|&s| Some(s) == except || self.key[&s] != Some(k))
            })
        }
        fn is_ancestor_or_self(&self, a: NodeId, mut n: NodeId) -> bool {
            loop {
                if n == a {
                    return true;
                }
                match self.parent[&n] {
                    Some(p) => n = p,
                    None => return false,
                }
            }
        }
        fn remove(&mut self, n: NodeId) {
            let kids = self.children.remove(&Some(n)).unwrap_or_default();
            for k in kids {
                self.remove(k);
            }
            let p = self.parent.remove(&n).unwrap();
            self.key.remove(&n);
            if let Some(list) = self.children.get_mut(&p) {
                list.retain(|&c| c != n);
            }
        }
        fn dump(&self) -> Vec<(NodeId, Option<NodeId>, Option<NodeKey>)> {
            let mut out = Vec::new();
            let mut stack: Vec<NodeId> = self.siblings(None).iter().rev().copied().collect();
            while let Some(n) = stack.pop() {
                out.push((n, self.parent[&n], self.key[&n]));
                stack.extend(self.siblings(Some(n)).iter().rev());
            }
            out
        }
    }

    fn dump(tree: &NodeTree) -> Vec<(NodeId, Option<NodeId>, Option<NodeKey>)> {
        tree.roots()
            .flat_map(|r| tree.subtree(r))
            .map(|n| (n, tree.parent(n), tree.key(n)))
            .collect()
    }

    /// Link invariants: prev/next and child counts agree, depths follow parents, `len` counts
    /// what is reachable, keys are unique among siblings.
    fn check_invariants(tree: &NodeTree) {
        let mut reachable = 0;
        let mut parents: Vec<Option<NodeId>> = vec![None];
        parents.extend(tree.iter().map(Some));
        for p in parents {
            let kids: Vec<NodeId> = match p {
                Some(p) => tree.children(p).collect(),
                None => tree.roots().collect(),
            };
            match p {
                Some(p) => assert_eq!(tree.child_count(p), kids.len()),
                None => assert_eq!(tree.root_count(), kids.len()),
            }
            let mut keys = Vec::new();
            for (i, &k) in kids.iter().enumerate() {
                assert_eq!(tree.parent(k), p);
                assert_eq!(tree.prev_sibling(k), i.checked_sub(1).map(|j| kids[j]));
                assert_eq!(tree.next_sibling(k), kids.get(i + 1).copied());
                let depth = p.map_or(0, |p| tree.depth(p).unwrap() + 1);
                assert_eq!(tree.depth(k), Some(depth));
                if let Some(key) = tree.key(k) {
                    assert!(!keys.contains(&key));
                    keys.push(key);
                }
                reachable += 1;
            }
        }
        assert_eq!(reachable, tree.len());
        assert_eq!(tree.iter().count(), tree.len());
    }

    #[derive(Debug, Clone)]
    enum Op {
        Spawn(u8, Option<u8>),
        Despawn(u8),
        SetKey(u8, Option<u8>),
        Move(u8, u8, u8),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            3 => (any::<u8>(), proptest::option::of(0_u8..4)).prop_map(|(p, k)| Op::Spawn(p, k)),
            1 => any::<u8>().prop_map(Op::Despawn),
            1 => (any::<u8>(), proptest::option::of(0_u8..4)).prop_map(|(n, k)| Op::SetKey(n, k)),
            1 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(n, p, b)| Op::Move(n, p, b)),
        ]
    }

    const KEYS: [&str; 4] = ["a", "b", "c", "d"];

    /// Picks a node of the model (or none, or a stale id) from a byte.
    fn pick(model: &Model, dead: &[NodeId], b: u8) -> Option<NodeId> {
        let live: Vec<NodeId> = model.parent.keys().copied().collect();
        match b % 8 {
            0 => None,
            1 => dead.get(usize::from(b) % dead.len().max(1)).copied(),
            _ if live.is_empty() => None,
            _ => Some(live[usize::from(b) % live.len()]),
        }
    }

    /// Applies one op to the tree and, if the model says it is valid, to the model; the two
    /// must agree on validity.
    fn step(
        tree: &mut NodeTree,
        model: &mut Model,
        dead: &mut Vec<NodeId>,
        tx_dead_from: &usize,
        op: &Op,
    ) {
        let key = |k: Option<u8>| k.map(|k| NodeKey::name(KEYS[usize::from(k)]));
        let live = |n: Option<NodeId>| n.is_some_and(|n| model.parent.contains_key(&n));
        match *op {
            Op::Spawn(p, k) => {
                let parent = pick(model, dead, p);
                let valid =
                    (parent.is_none() || live(parent)) && model.key_free(parent, key(k), None);
                let mut desc = NodeDesc::element();
                desc.key = key(k);
                let r = tree.spawn(parent, desc);
                assert_eq!(r.is_ok(), valid, "{op:?} {r:?}");
                if let Ok(id) = r {
                    model.parent.insert(id, parent);
                    model.key.insert(id, key(k));
                    model.children.entry(parent).or_default().push(id);
                }
            }
            Op::Despawn(n) => {
                let Some(node) = pick(model, dead, n) else {
                    return;
                };
                // Inside a transaction, despawning a node already despawned in it is a no-op.
                let removing = tree.in_transaction()
                    && dead.get(*tx_dead_from..).is_some_and(|d| d.contains(&node));
                let valid = live(Some(node)) || removing;
                assert_eq!(tree.despawn(node).is_ok(), valid, "{op:?}");
                if valid && !removing {
                    let before: Vec<NodeId> = model.parent.keys().copied().collect();
                    model.remove(node);
                    dead.extend(before.into_iter().filter(|n| !model.parent.contains_key(n)));
                }
            }
            Op::SetKey(n, k) => {
                let Some(node) = pick(model, dead, n) else {
                    return;
                };
                let valid =
                    live(Some(node)) && model.key_free(model.parent[&node], key(k), Some(node));
                assert_eq!(tree.set_key(node, key(k)).is_ok(), valid, "{op:?}");
                if valid {
                    model.key.insert(node, key(k));
                }
            }
            Op::Move(n, p, b) => {
                let Some(node) = pick(model, dead, n) else {
                    return;
                };
                let parent = pick(model, dead, p);
                if !live(Some(node)) || (parent.is_some() && !live(parent)) {
                    assert!(tree.move_node(node, parent, None).is_err());
                    return;
                }
                let sibs = model.siblings(parent).to_vec();
                let before = if b % 3 == 0 || sibs.is_empty() {
                    None
                } else {
                    Some(sibs[usize::from(b) % sibs.len()])
                };
                let cycle = parent.is_some_and(|p| model.is_ancestor_or_self(node, p));
                let same_parent = model.parent[&node] == parent;
                let valid =
                    !cycle && (same_parent || model.key_free(parent, model.key[&node], None));
                let r = tree.move_node(node, parent, before);
                assert_eq!(r.is_ok(), valid, "{op:?} {r:?}");
                if valid && before != Some(node) {
                    let old = model.parent[&node];
                    model.children.get_mut(&old).unwrap().retain(|&c| c != node);
                    let list = model.children.entry(parent).or_default();
                    let at = before
                        .and_then(|b| list.iter().position(|&c| c == b))
                        .unwrap_or(list.len());
                    list.insert(at, node);
                    model.parent.insert(node, parent);
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// Against the naive model: every op agrees on validity and on the resulting tree;
        /// a rolled-back transaction restores the tree exactly; invariants hold throughout.
        #[test]
        fn matches_naive_model(txs in proptest::collection::vec(
            (proptest::collection::vec(op(), 0..12), any::<bool>(), any::<bool>()), 0..24)) {
            let mut tree = NodeTree::new(UiLimits::default());
            let mut model = Model::default();
            let mut dead = Vec::new();
            for (ops, in_tx, commit) in txs {
                let saved = (model.clone(), dead.clone(), dump(&tree), tree.len());
                if in_tx {
                    tree.begin().unwrap();
                }
                let tx_dead_from = dead.len();
                for op in &ops {
                    step(&mut tree, &mut model, &mut dead, &tx_dead_from, op);
                    prop_assert_eq!(dump(&tree), model.dump());
                }
                if in_tx && !commit {
                    tree.rollback();
                    (model, dead, _, _) = saved.clone();
                    prop_assert_eq!(dump(&tree), saved.2);
                    prop_assert_eq!(tree.len(), saved.3);
                } else if in_tx {
                    tree.commit();
                }
                let _ = tree.drain_removed().count();
                prop_assert_eq!(dump(&tree), model.dump());
                check_invariants(&tree);
                // Dirty visits see only present nodes, and an emptied queue stays empty.
                let mut visited = Vec::new();
                tree.visit_dirty(DirtyFlags::ALL, |n| visited.push(n));
                prop_assert!(visited.iter().all(|&n| tree.contains(n)));
                tree.compact_dirty();
                prop_assert!(!tree.has_dirty());
            }
        }
    }

    #[test]
    fn limits_are_enforced() {
        let mut tree = NodeTree::new(UiLimits::default().with_max_nodes(3).with_max_depth(2));
        let a = tree.spawn(None, NodeDesc::element()).unwrap();
        let b = tree.spawn(Some(a), NodeDesc::element()).unwrap();
        assert!(matches!(
            tree.spawn(Some(b), NodeDesc::element()),
            Err(UiError::TooDeep { limit: 2 })
        ));
        tree.spawn(None, NodeDesc::element()).unwrap();
        assert!(matches!(
            tree.spawn(None, NodeDesc::element()),
            Err(UiError::TooManyNodes { limit: 3 })
        ));
        // Moving a subtree under a deeper parent is checked against the limit too.
        let c = tree.roots().nth(1).unwrap();
        assert!(matches!(
            tree.move_node(a, Some(c), None),
            Err(UiError::TooDeep { .. })
        ));
    }

    #[test]
    fn deep_tree_is_iterative() {
        let depth = 100_000;
        let mut tree = NodeTree::new(
            UiLimits::default()
                .with_max_depth(depth + 1)
                .with_max_nodes(depth + 1),
        );
        let root = tree.spawn(None, NodeDesc::element()).unwrap();
        let mut last = root;
        for _ in 0..depth {
            last = tree.spawn(Some(last), NodeDesc::element()).unwrap();
        }
        assert_eq!(tree.subtree(root).count(), depth as usize + 1);
        assert_eq!(tree.depth(last), Some(depth));
        tree.despawn(root).unwrap();
        assert!(tree.is_empty());
        assert_eq!(tree.drain_removed().count(), depth as usize + 1);
    }

    #[test]
    fn dirty_queue_visits_only_dirty_nodes() {
        let mut tree = NodeTree::new(UiLimits::default());
        let a = tree.spawn(None, NodeDesc::element()).unwrap();
        let b = tree.spawn(Some(a), NodeDesc::element()).unwrap();
        let mut seen = Vec::new();
        tree.visit_dirty(DirtyFlags::LAYOUT, |n| seen.push(n));
        assert_eq!(seen, [a, b]);
        assert_eq!(
            tree.dirty(a),
            DirtyFlags::STYLE | DirtyFlags::ANIMATE | DirtyFlags::PAINT
        );
        tree.visit_dirty(DirtyFlags::ALL, |_| {});
        tree.compact_dirty();
        assert!(!tree.has_dirty());
        assert_eq!(tree.visit_dirty(DirtyFlags::ALL, |_| {}), 0);
        tree.mark_dirty(b, DirtyFlags::PAINT).unwrap();
        assert_eq!(tree.visit_dirty(DirtyFlags::LAYOUT, |_| {}), 0);
        assert_eq!(tree.visit_dirty(DirtyFlags::PAINT, |_| {}), 1);
    }

    #[test]
    fn reserved_ids_are_invisible_until_inserted() {
        let mut tree = NodeTree::new(UiLimits::default());
        let id = tree.reserve().unwrap();
        assert!(!tree.contains(id) && tree.is_reserved(id));
        assert_eq!(tree.roots().count(), 0);
        tree.insert(id, None, NodeDesc::element()).unwrap();
        assert!(tree.contains(id) && !tree.is_reserved(id));
        let other = tree.reserve().unwrap();
        tree.unreserve(other).unwrap();
        assert!(tree.unreserve(other).is_err());
    }
}
